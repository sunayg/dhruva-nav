// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine facade: one object the app talks to.
//!
//! # Threads and locks
//! * `core` (one `Mutex`) holds the safety store (anchor watch, Boat GPS and
//!   MOB are saved there; a `SafetySlot`: open, or `Waiting` while the file
//!   is locked past the open wait, when every read and write fails), the
//!   anchor watch, simulator, route follower,
//!   track recorder, latest fix and the cached Boat GPS answer. Every fix
//!   and tick runs under it, so they are handled one at a time in order.
//!   `core` never waits on the main data file. Track points and the MOB
//!   track start go on `tracks` (a `TrackQueue`: its own short lock, no
//!   file); the thread `dhruva-tracks` writes them to main on a connection
//!   of its own. The writer takes no engine lock. A track it finds deleted
//!   is reported by `take_gone`, which code under `core` checks. Pushes
//!   happen under `core`, so the queue holds the changes in the order
//!   `core` made them, and main sees that order.
//! * `data` (a `Mutex<DataSlot>`) is the main data file `dhruva.sqlite`:
//!   marks, routes, tracks, chart and other settings. It may wait up to 5 s
//!   on the file, and so may block its callers, but never the tick, a fix or
//!   an alarm. The slot is `Unavailable` until the thread `dhruva-data-open`
//!   has opened main (and while main is damaged or locked): its setters
//!   return `DataUnavailable`. `data_state` (a leaf lock) mirrors the slot's
//!   error for `data_store_error`, which never waits for `data`.
//! * `aux` (an `Aux`) is another connection to the main file, opened when
//!   first used and closed while `data` is unavailable (then it returns
//!   `DataUnavailable`). Track reads, lists and deletes and the track-length
//!   backfill (thread `dhruva-backfill`, a `Weak` like the tick thread) run
//!   on it, so a big track never holds `data`.
//! * Open order (`Engine::open`): the safety store, the restore of the
//!   watches and of following, the tick, then the thread `dhruva-data-open`.
//!   That thread opens main (up to 5 s on a lock; a damaged file is checked
//!   on a read-only connection first and never written), installs its
//!   settings, runs `split` on a safety connection of its own (never
//!   `core`), restores what the split copied into a new safety file, and
//!   starts the chart scan and the tide library. A locked main is tried
//!   again every 10 s. `open` waits at most `OPEN_WAIT` (600 ms) for the
//!   first try, so a main that opens at once is open when `open` returns
//!   (callers and tests can read marks and settings), and a slow or broken
//!   one never holds the watches up. With the test hook `stop_after`, the
//!   split runs inside `open` instead, so the open can stop as a crash
//!   would.
//! * A safety file that is missing (main paired), damaged or locked never
//!   fails the open and never starts silent: the MOB sounds `StateLost` and
//!   the anchor strip says the state was lost. A damaged file is kept as
//!   `.bad-<time>` and a new one made; a locked one is not touched and gets
//!   no marker (the file is whole; this run only could not read it). A
//!   `lost` marker in the `meta` of a new file (made after damage, or after
//!   a missing file that main's pairing shows was lost) makes every later
//!   open sound too (also a second engine whose own split lost the race),
//!   until `clear_mob` removes it. A missing file is only known once main is open
//!   and the split has run on `dhruva-data-open`: that thread then calls
//!   `safety_lost_late`, which takes `core` only. For a locked file the
//!   thread `dhruva-safety-open` tries again every 10 s and `merge_safety`
//!   takes up what the file holds. A MOB pressed meanwhile keeps sounding:
//!   the stored marks are merged into it (no duplicates, oldest press
//!   first, each mark keeps its own press time), the result is saved, and
//!   the stored JSON is also copied to the next free `mob_unreadable*` key.
//!   A missing safety file with a damaged main sounds at once; so does a
//!   version 4 upgrade with a damaged main, since the engine cannot tell
//!   whether that file held state.
//! * Failed safety writes (the MOB, and following) are tried again every
//!   10 s. A tick or a MOB press on a locked safety file tries the file at
//!   most once (issue #47): the MOB save goes first and the follow
//!   reconcile waits for the next tick. A route deleted while the safety
//!   file is locked stays deleted. A leftover `mob.json` is read at restore
//!   and removed after the first successful safety save.
//! * `clear_mob` writes the marks to main with `core` released, then takes
//!   `core` and deletes the `mob` key. If the MOB changed meanwhile it
//!   starts again (at most 3 tries). A new mark stops it at once with "The
//!   MOB changed during Clear; try again": the MOB stays active and sounding.
//! * Lock rule: the order is `data`, then `core`. Code holding `core` never
//!   takes `data`, `aux` or any other main connection. `data` and `aux` are
//!   never held together. The queue's lock is a leaf: nothing is taken
//!   under it. `data` is taken before `charts` (settings) and
//!   `core` before `charts`. The GPX import takes `import_lock`, then
//!   `core` only to send an event, and uses a connection of its own.
//! * `charts` (a `Mutex`) only guards a swap of the chart set, the S-52
//!   settings and the draw-list cache. Tiles are rendered with no engine
//!   lock held: the method clones the `Arc<TileRenderer>` and lets go.
//!   Chart scans also run without a lock.
//! * Vector tiles: `vector_tile` takes the renderer, the S-52 settings and
//!   the chart generation in one go under `charts`, builds the draw list
//!   with no lock held, and keeps it only if the generation has not moved
//!   meanwhile. Every change of what is drawn (a scan installed, a group,
//!   detail, hidden chart or S-52 settings change) bumps the generation
//!   and empties the cache, so a cached list never outlives it.
//!   `objects_at` takes and loads the same way, and records a cell that
//!   failed to load only if the generation has not moved; it caches
//!   nothing.
//! * The first chart scan runs on its own thread, started after the anchor
//!   watch is restored and the tick thread runs, so a slow or huge chart
//!   folder never delays the watch. Before it walks the folders it shows
//!   the saved chart list (`charts.list`, issue #89) and the built-in base
//!   map and sends `ChartsChanged`: no chart is opened until it is drawn.
//!   The scan then opens only new or changed files; if it finds just what
//!   the list held, the charts shown stay, else its result is installed
//!   and it sends `ChartsChanged` again. A `set_chart_dirs` meanwhile
//!   wins: the first scan's result is dropped if the chart set changed
//!   under it. No alarm, route or MOB logic reads the charts.
//! * After a scan is installed, prepared ENC cells (`.dpc`) no chart uses
//!   are deleted, with only `rescan` held (so no other scan is preparing
//!   cells meanwhile), and only if every chart folder could be read. The
//!   first scan prunes after it has sent `ChartsChanged`.
//! * `subscribers` is a leaf lock: nothing else is taken while it is held.
//!   Events are sent while `core` is held so that every subscriber sees them
//!   in the order they happened (sending on an unbounded channel never
//!   blocks).
//! * A tick thread holds only a `Weak` to the engine and wakes once a second.
//!   Dropping the engine closes its stop channel, which wakes it at once.
//!
//! # Fixes
//! Device fixes (`push_fix`) and simulator fixes (from the tick).
//!
//! * Anchor watch (only while the device is marked Boat GPS): every device
//!   fix reaches it, also while the simulator runs, so a forgotten simulator
//!   can never hide the real boat. Simulator fixes reach it only until the
//!   first device fix since the watch was armed or the simulator was
//!   started (off to on), whichever is later; from then on they are latched
//!   out until the next `arm_anchor` or simulator start. On land, with
//!   no GPS, the simulator can still drive the watch. No time window, so a
//!   clock step cannot let the simulator back in.
//! * Everything else (`last_fix`, `Fix` events, route follower, track):
//!   while the simulator runs it uses only simulator fixes (land testing);
//!   otherwise device fixes. Stopping the simulator clears a simulated
//!   `last_fix`. The simulator is never saved, so it is off after a restart.
//! * Man overboard: every device fix reaches the MOB watch (not gated on
//!   Boat GPS), also while the simulator runs. Simulator fixes reach it only
//!   on land. The MOB watch has its own latch that shuts them out for good
//!   while the MOB lasts. It is set by a device fix, by a press with a device
//!   fix since the simulator started, by a press whose mark came from a
//!   device fix, or by a press with the simulator off. Nothing resets it
//!   while the MOB is active: not `arm_anchor`, not a simulator restart, not
//!   a later press. A press also never uses a simulator position (as mark or
//!   as last known) once simulator fixes are excluded. The press prefers a
//!   device fix received in the last 30 s. While a MOB is active the track
//!   recorder takes MOB-path fixes only and the route follower gets none.
//! * A fix with accuracy worse than 100 m, or a non-finite accuracy or
//!   position, is not given to the route follower or the track recorder.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, Weak};
use std::thread::JoinHandle;

use chrono::{DateTime, Duration, Utc};
use dhruva_charts::auto_groups as auto_group_ids;
use dhruva_charts::builtin_basemap;
use dhruva_charts::quilt::{stack_key, too_far_out, too_rough};
use dhruva_charts::{
    Band, Catalog, ChartGroup, ChartInfo, ChartKind, ChartSource, Drawn, GroupElement,
    PREPARED_CACHE_BYTES, QuiltSettings, ScanOptions, TileRenderer,
};
use dhruva_core::WmmModel;
use dhruva_core::{
    ColourMode, LatLon, M_PER_NM, TileId, distance_nm, lonlat_to_world_px, norm_lon,
    world_px_to_lonlat,
};
use dhruva_s52::{
    CacheKey, DRAW_LIST_CACHE_BYTES, DrawList, DrawListCache, Library, PickRequest, RasterClip,
    S52Settings, VectorRequest, build_draw_list_ranked, pick, tile_zoom,
};
use dhruva_s57::catalogue::{attribute_name, describe_value, object_class_name};
use dhruva_s57::{
    CellMeta, CellSource, Feature, PreparedCell, Prim, UpdateIssue, UpdateIssueKind, prune_prepared,
};
use uuid::Uuid;

use crate::anchor::{AnchorConfig, AnchorState, AnchorWatch};
use crate::chart_problem::{CM93_SKIPPED, OPEN_FAILED, VECTOR_FAILED};
use crate::chart_tidy::{self, ChartNotice};
use crate::colours::{self, ColoursAsk, ColoursNow, Sight};
use crate::data_slot::{
    Aux, DataSlot, DataStoreCause, DataStoreError, MISSING_NOTICE, MainOpen, OPENING_MESSAGE,
    open_main,
};
use crate::error::EngineError;
use crate::folder_order::{FolderFacts, effective_order, merge_moved};
use crate::follow::{DEFAULT_ARRIVAL_RADIUS_NM, FollowStatus, RouteFollower};
use crate::gps_rate::{FixIntervalMeter, GpsRequest, gps_request};
use crate::import::{self, ImportPlan, SourceEntry, StoppedImport};
use crate::import_job::{self, JobEnd, JobObserver, JobSnapshot};
use crate::import_report::ImportReport;
use crate::mob::{
    LastKnown, MOB_FIX_MAX_AGE, MobMark, MobState, MobWatch, PressContext, SavedMob, merge_marks,
};
use crate::mob_sidecar;
use crate::model::{Route, RouteSummary, Track, TrackPoint, TrackSummary, Waypoint};
use crate::motion::{Motion, MotionSmoother};
use crate::places;
use crate::position::{FixSource, PositionFix, SimConfig, Simulator};
use crate::safety_split::split;
use crate::safety_store::{
    KEY_ANCHOR, KEY_BOAT_GPS, KEY_FOLLOW, KEY_FOLLOW_SUSPENDED, KEY_MOB, KEY_MOB_TRACK,
    KEY_MOB_UNREADABLE, META_LOST, SAFETY_FILE, SafetyOpenError, SafetySlot, SafetyStore,
};
use crate::store::Store;
use crate::tapped::{
    at_lighthouse, depth_unknown, is_notice, kind, light_lines, main_and_depth, metres, on_object,
    same_place, water_level,
};
use crate::track_writer::{TrackOp, TrackQueue, spawn_writer};
use crate::variation::{self, ModelInfo, ModelSource, Variation, VariationSource};
use dhruva_s57::Geometry;

type Result<T> = std::result::Result<T, EngineError>;

/// Source of "now" for every timer in the engine.
pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// One S-52 symbol: (id, atlas rect x/y/w/h in pixels, pivot in pixels
/// from the rect's top-left, drawn width and height in millimetres).
pub type S52Symbol = (u16, [u16; 4], [i16; 2], [f32; 2]);

/// One attribute of a chart object, as a person reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectAttribute {
    /// S-57 acronym (`COLOUR`), or the code as text if unknown.
    pub acronym: String,
    /// Readable name (`Colour`); the acronym if unknown.
    pub name: String,
    /// Decoded value (`red`, `2.4 m`).
    pub value: String,
}

/// One chart object under a point.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartObject {
    /// Object class acronym (`BOYLAT`).
    pub class: String,
    /// Readable class name (`Buoy, lateral`); the acronym if unknown.
    pub class_name: String,
    /// OBJNAM, if it has one.
    pub name: Option<String>,
    pub prim: Prim,
    /// Every attribute, by acronym, OBJNAM included. A sounding's depth is
    /// its `VALSOU`.
    pub attributes: Vec<ObjectAttribute>,
    /// The text of the file TXTDSC (or else NTXTDS) names, from the cell's
    /// folder: its first 16 KiB. `None` when there is none or it cannot be
    /// read.
    pub text: Option<String>,
    /// For a CM93 object: the index in [`ObjectsAt::areas`] of the data
    /// area it lies in; `None` for any other object.
    pub area: Option<usize>,
    /// What a person calls it: `Red buoy`, or else [`Self::class_name`].
    pub kind: String,
    /// The lights at a point object's place, each as on a paper chart
    /// (`Fl R 4s 4M`); empty when unlit.
    pub light_lines: Vec<String>,
    /// A light known to reach 10 nm or more stands at its place.
    pub lighthouse: bool,
    /// The depth range of a depth or dredged area (DRVAL1, DRVAL2), metres.
    pub depth_min_m: Option<f64>,
    pub depth_max_m: Option<f64>,
    /// VALSOU, metres: a sounding's depth, or the depth over a wreck, rock
    /// or obstruction.
    pub sounding_m: Option<f64>,
    /// A danger or a rule about the place (wreck, rock, obstruction,
    /// caution or restricted area): told even when the tap was for
    /// something else.
    pub notice: bool,
    /// A wreck, rock or obstruction under or at the water whose depth the
    /// chart does not give.
    pub depth_unknown: bool,
    /// How a wreck, rock or obstruction sits to the water (WATLEV), in
    /// words; `None` when the chart does not say or it adds nothing.
    pub water_level: Option<String>,
}

/// The depth at a tapped point, metres. `max_m` equals `min_m` for one
/// sounding and is `None` when the chart gives only the least depth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthRange {
    pub min_m: f64,
    pub max_m: Option<f64>,
}

/// The cell the objects come from.
#[derive(Debug, Clone, PartialEq)]
pub struct CellSummary {
    pub name: String,
    pub edition: u32,
    pub update: u32,
    pub issue_date: String,
    /// Compilation scale denominator; `None` when the cell gives none
    /// (CSCL 0: the chart list then ranks it as `S57Cell::NO_SCALE`).
    pub scale: Option<u32>,
    /// Set when the producer has cancelled the cell, or when some of its
    /// update files could not be applied; not for ignored files of
    /// another edition.
    pub warning: Option<String>,
    /// For a CM93 cell: `CM93 (not official), {level} {cell}, {year}`
    /// (no `, {year}` when the cell gives none); `None` for any other.
    pub source_label: Option<String>,
}

/// A CM93 data area under a tap: the unit an offset is saved for.
#[derive(Debug, Clone, PartialEq)]
pub struct Cm93AreaInfo {
    /// Stable key, to pass to [`Engine::set_cm93_offset`]; starts with the
    /// set's id and `|`.
    pub key: String,
    /// `{level} {cell}{subcell}`.
    pub label: String,
    /// Scale denominator of the area's level.
    pub scale: u32,
    /// Year of the area's chart data (0 when the cell gives none).
    pub year: u32,
    /// The offset in force, ground metres.
    pub east_m: f64,
    pub north_m: f64,
    /// The chart's own WGS 84 shift, if any, as the offset that applies
    /// it: ground metres (east, north). Not applied.
    pub wgs_shift_m: Option<(f64, f64)>,
}

/// What a tap on a vector chart finds.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectsAt {
    /// `None` when nothing was found.
    pub cell: Option<CellSummary>,
    pub objects: Vec<ChartObject>,
    /// The CM93 areas the objects refer to (by [`ChartObject::area`]).
    pub areas: Vec<Cm93AreaInfo>,
    /// The index in `objects` of the one the tap was for; `None` in open
    /// water, where the depth says it.
    pub main: Option<usize>,
    /// The tap was on something drawn (a buoy, a light, a wreck, a bridge or
    /// another point object): `main` is what it was for, not a stand-in.
    pub on_object: bool,
    /// The depth at the point; `None` when the chart does not say.
    pub depth: Option<DepthRange>,
}

/// Shown with a cell some of whose updates could not be applied.
const OUT_OF_DATE: &str = "Some updates could not be applied; this chart may be out of date.";
/// Shown with a cell its producer has cancelled.
const CANCELLED: &str = "This chart has been cancelled by its producer and should not be used.";
/// Most bytes of a TXTDSC/NTXTDS file read.
const TEXT_MAX_BYTES: u64 = 16 * 1024;

/// Folder (in the data folder) the built-in base map's files are written to.
const BUILTIN_BASEMAP_DIR: &str = "builtin-basemap";
const DB_FILE: &str = "dhruva.sqlite";
/// Folder in the data folder for prepared ENC cells (`.dpc`): only a cache,
/// kept across restarts so a cell is not parsed again.
const PREPARED_DIR: &str = "prepared";
/// The saved chart list (issue #89): what the last scan found, so a start
/// shows the charts before the folders are checked again.
const CHART_LIST_FILE: &str = "charts.list";
/// Highest zoom a tile is drawn at (as the raster renderer).
const MAX_ZOOM: u8 = 22;
/// "Show" of a pack passes over a chart whose bounds are more than this many
/// times the pack's area (twice as far each way): a general chart shipped
/// with it, not what was asked to be seen. A pack's own coastal chart is
/// about the size of its area.
const OVERVIEW_TIMES: f64 = 4.0;
const KEY_CHART_DIRS: &str = "chart_dirs";
/// The Charts folders the platform gave, with when each was last given
/// (JSON list of `KnownLibrary`). One it no longer gives (an SD card that
/// is out) is named as unreadable until it comes back or is forgotten.
const KEY_LIBRARY_KNOWN: &str = "library_dirs_known";
/// The most Charts folders remembered.
const LIBRARY_KNOWN_MAX: usize = 8;
/// A Charts folder not given for this long is forgotten (a card lost for
/// good must not be named forever).
const LIBRARY_FORGET_MS: i64 = 30 * 24 * 3600 * 1000;
/// Start of the message for a saved folder the platform does not let the
/// app read (a v0.1.0 folder on Android 11+).
pub const NO_ACCESS_PREFIX: &str = dhruva_charts::NO_ACCESS_PREFIX;
/// Start of the message for a saved Charts folder that is not there.
pub(crate) const MISSING_PREFIX: &str = dhruva_charts::MISSING_PREFIX;
const KEY_GROUP_ACTIVE: &str = "chart_group_active";
/// "true" / "false": automatic groups per chart folder (missing: on).
const KEY_GROUPS_AUTO: &str = "chart_groups_auto";
const KEY_DETAIL: &str = "chart_detail";
const KEY_HIDDEN: &str = "hidden_charts";
/// Charts and packs the user switched off ("Charts here"), as a JSON list
/// of paths. Every other chart shows.
const KEY_CHARTS_OFF: &str = "charts_off";
/// Names the user gave chart folders, as a JSON object of folder path to
/// name. Used in "Charts here", the empty-map messages and the folder's
/// automatic group.
const KEY_FOLDER_NAMES: &str = "chart_folder_names";
/// The order the user put chart folders in, top (drawn last) first, as a
/// JSON list of folder paths. Folders not in it take their default place
/// (`folder_order`); paths no longer folders are kept.
const KEY_FOLDER_ORDER: &str = "chart_folder_order";
/// S-52 display settings, as JSON.
const KEY_S52: &str = "s52";
/// Set in a data file that replaced one whose chart depths are gone. Read
/// only while `KEY_S52` is absent, so saving the depths makes it moot.
const KEY_S52_LOST: &str = "s52_lost";
/// `s52_restore_error` while the data file can't be used.
const S52_UNAVAILABLE: &str =
    "the saved chart depths could not be read: the data file can't be used";
/// `s52_restore_error` for a file marked with `KEY_S52_LOST`.
const S52_REPLACED: &str = "the saved chart depths are lost: a new data file was started";
/// OpenCPN's chart zoom modifier range.
const DETAIL_RANGE: std::ops::RangeInclusive<i8> = -5..=5;
const KEY_RECORDING: &str = "recording_track";
/// How long a track read waits for queued points to reach main.
const TRACK_READ_WAIT: std::time::Duration = std::time::Duration::from_secs(1);
/// After a failed MOB save, the tick tries again no sooner than this.
const MOB_SAVE_RETRY: Duration = Duration::seconds(10);
const MOB_STATE_LOST_TEXT: &str = "MOB STATE LOST ON RESTART \u{2014} mark again if still needed";
/// The anchor strip when the safety state was lost.
const ANCHOR_LOST_TEXT: &str = "Anchor watch state was lost. Arm again if needed.";
/// What the MOB strip says in a lost safety file's own words.
const SAFETY_UNREADABLE: &str = "the safety file could not be read";
/// The wait between tries at a locked safety file.
const SAFETY_RETRY: std::time::Duration = std::time::Duration::from_secs(10);
const KEY_VARIATION: &str = "variation";
/// The user's own magnetic model, in the data folder.
const MODEL_FILE: &str = "WMM.COF";

/// Fixes worse than this are not used for route following or tracks.
const MAX_NAV_ACCURACY_M: f64 = 100.0;
/// A track point is added when the boat has moved this far ...
const TRACK_MIN_DIST_M: f64 = 10.0;
/// ... or this much time has passed since the last point.
const TRACK_MIN_INTERVAL: Duration = Duration::seconds(10);
const TICK: std::time::Duration = std::time::Duration::from_secs(1);
/// The displayed fix is old when nothing has followed it for this long: three
/// times the slowest rate the GPS is read at (5 s), so one or two missed
/// fixes don't count.
const POSITION_OLD_AFTER: Duration = Duration::seconds(15);

pub struct EngineConfig {
    /// Folder for `dhruva.sqlite`; created if missing.
    pub data_dir: PathBuf,
    /// Chart folders used until the user picks some with `set_chart_dirs`
    /// (a saved `chart_dirs` setting wins over this).
    pub chart_dirs: Vec<PathBuf>,
    /// Test hook: replaces the system clock.
    #[doc(hidden)]
    pub clock: Option<Clock>,
    /// Test hook: no background tick; the test calls `Engine::tick`.
    #[doc(hidden)]
    pub no_tick_thread: bool,
    /// Test hook: bytes of prepared ENC cells kept in memory (`None`: the
    /// default, `PREPARED_CACHE_BYTES`). 0 loads a cell again for every
    /// tile.
    #[doc(hidden)]
    pub prepared_cache_bytes: Option<usize>,
    /// Test hook: no tide library. No load thread starts, tide queries are
    /// empty and no `TidesChanged` is sent.
    #[doc(hidden)]
    pub no_tides: bool,
    /// The platform limits what the app may read (Android before
    /// all-files access): a chart folder with no chart in it may be one it
    /// cannot see, so an active automatic group there is kept, not dropped.
    pub storage_limited: bool,
    /// Starts the plugin host. `None`: plugins are unavailable and the app
    /// shows "Plugin host not found".
    pub plugin_launcher: Option<Arc<dyn crate::plugins::HostLauncher>>,
    /// `--no-plugins`: no plugin thread starts and no plugin file is opened.
    pub plugins_disabled: bool,
    /// Test hooks for the plugin supervisor (a clock, where code comes
    /// from). Leave at the default.
    #[doc(hidden)]
    pub plugin_hooks: crate::plugins::PluginHooks,
    /// This device's own GPS is carried (a phone or tablet: Android's
    /// location provider). Such a device never runs the anchor watch: it
    /// can't be the Boat GPS and arming is refused. True on Android.
    pub own_gps_portable: bool,
    /// The app's own Charts folders (one per storage volume on Android;
    /// empty on Linux). They are always chart folders: scanned in addition
    /// to the saved `chart_dirs`, never saved into that setting, never
    /// removed by `set_chart_dirs`, and made at open if missing. Imports
    /// write only here.
    pub library_dirs: Vec<PathBuf>,
    /// Test hook: free bytes on the volume holding a path, for downloads
    /// (`None`: the real free space).
    #[doc(hidden)]
    pub free_bytes_for_tests: Option<fn(&Path) -> std::io::Result<u64>>,
    /// Test hook: downloads may use `http://127.0.0.1`.
    #[doc(hidden)]
    pub download_http_for_tests: bool,
}

impl EngineConfig {
    pub fn new(data_dir: PathBuf, chart_dirs: Vec<PathBuf>) -> Self {
        Self {
            data_dir,
            chart_dirs,
            clock: None,
            no_tick_thread: false,
            prepared_cache_bytes: None,
            no_tides: false,
            storage_limited: false,
            plugin_launcher: None,
            plugins_disabled: false,
            plugin_hooks: Default::default(),
            own_gps_portable: cfg!(target_os = "android"),
            library_dirs: Vec::new(),
            free_bytes_for_tests: None,
            download_http_for_tests: false,
        }
    }
}

/// Why the active automatic chart group was dropped for All charts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupNotice {
    /// Its folder is no longer a chart folder or holds no charts.
    Gone { name: String },
    /// Its folder could not be read; the group is kept and comes back with
    /// the next good scan.
    Unreadable { name: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum EngineEvent {
    /// A fix, with the variation at the boat (`None` for a bad position).
    ///
    /// `fix` is the raw fix. `shown` is the smoothed speed and course for
    /// display only.
    Fix {
        fix: PositionFix,
        var: Option<Variation>,
        shown: Motion,
    },
    Anchor(AnchorState),
    /// The position is not current. Either the displayed one is old (no fix
    /// for [`POSITION_OLD_AFTER`], or stopping the simulator took its fix
    /// away), or there is none at all while a route is followed or a MOB is
    /// on ([`Engine::position_missing`]). Sent once per loss; the next `Fix`
    /// ends it. The screen reads `last_fix`, `position_is_old` and
    /// `position_missing` again.
    PositionOld,
    Follow(Option<FollowStatus>),
    /// The man-overboard state: on every change and once a second while
    /// a MOB is active (for the elapsed time).
    Mob(MobState),
    ChartsChanged,
    /// A chart import is copying: bytes copied so far across the whole
    /// plan, and its total. At most one every 250 ms, and one at the total
    /// before the set is moved into place.
    ImportProgress {
        id: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    /// A chart import ended: done (the set is in place), stopped (kept, it
    /// can resume) or cancelled.
    ImportEnded {
        id: String,
        end: JobEnd,
    },
    /// The tide library finished a (re)load.
    TidesChanged,
    /// A GPX import added marks, routes or tracks.
    DataChanged,
    /// The main data file became unavailable (`Some`, with the reason), or
    /// is open again (`None`).
    DataStore(Option<DataStoreError>),
    /// Something changed in the plugin system. Never sent by the anchor, MOB
    /// or route paths.
    Plugins(crate::plugins::PluginEvent),
    /// A chart download job: on every phase change, and at most every
    /// 250 ms while it downloads.
    Download(crate::downloads::DownloadJob),
    /// What the GPS source should do: on every change.
    GpsRequest(GpsRequest),
}

/// Test hook: runs inside a chart install while `charts` is held.
#[doc(hidden)]
pub type InstallPause = Arc<dyn Fn() + Send + Sync>;

/// A stage of the once-a-second tick that can be made to panic once, to
/// test that one stage cannot stop another.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickStage {
    Anchor,
    Mob,
    Position,
}

/// How many times `clear_mob` starts over when the MOB moves meanwhile.
const CLEAR_TRIES: usize = 3;

/// What `clear_mob` copied under `core` before it wrote main.
struct ClearPlan {
    seen_gen: u64,
    /// Every mark the plan saw, so a new press can be told from other changes.
    mark_ids: Vec<Uuid>,
    waypoints: Vec<Waypoint>,
    report: MobClearReport,
    /// An unreadable MOB's copy: key and JSON.
    extra: Option<(String, String)>,
}

/// What `clear_mob` did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MobClearReport {
    /// Ids of the waypoints written (equal to the mark ids).
    pub saved: Vec<Uuid>,
    /// Numbers of the marks that had no position at all.
    pub skipped: Vec<u32>,
    /// The route that was followed before the MOB: id and name.
    pub resume_route: Option<(Uuid, String)>,
    /// What became of the track man overboard started.
    pub track: MobClearTrack,
}

/// The man overboard track that `clear_mob` stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MobClearTrack {
    /// Nothing to say: no such track was stopped, or it has no points.
    #[default]
    None,
    /// It is stopped, and its points are in the main file.
    Saved,
    /// It is stopped; its points are not all in the main file yet.
    NotYet,
}

/// Test hooks for `Engine::open_with_hooks`.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct OpenHooks {
    /// Called on the data-open thread just before the split starts, so a
    /// test can let another engine finish its open first.
    pub before_split: Option<InstallPause>,
    /// Make the split from the old single file stop after this step, as a
    /// crash there would.
    pub stop_after: Option<crate::safety_split::SplitStep>,
    /// A damaged safety file is moved aside as usual, but the new file then
    /// cannot be opened (locked), as if another program took it.
    pub bad_then_locked: bool,
    /// The data-open thread cannot use the safety file (as if it were
    /// locked just for that thread): it cannot tell the safety state is new.
    pub data_thread_blind_to_safety: bool,
    /// The first chart scan panics as soon as it starts.
    pub first_scan_panics: bool,
    /// Called on the first scan's thread after the saved chart list and
    /// the base map are shown, before the chart folders are checked.
    pub before_chart_scan: Option<InstallPause>,
    /// Called on the download thread when a job starts its move into the
    /// Charts folder (cancel and pause are refused from here on), before
    /// the rename.
    #[doc(hidden)]
    pub before_download_commit: Option<InstallPause>,
    /// Called on the download thread at each step of a job's commit; when
    /// it returns true the commit stops there and touches nothing more,
    /// as a kill at that point would.
    #[doc(hidden)]
    pub download_commit_step: Option<crate::downloads::CommitHook>,
    /// Called on the background thread that deals with a discarded job's
    /// folders, before it touches them.
    #[doc(hidden)]
    pub before_download_discard: Option<InstallPause>,
    /// How long a job's commit waits for an open chart import to end, in
    /// place of the ten minutes.
    #[doc(hidden)]
    pub download_import_wait: Option<std::time::Duration>,
}

impl std::fmt::Debug for OpenHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenHooks")
            .field("stop_after", &self.stop_after)
            .field("bad_then_locked", &self.bad_then_locked)
            .field("before_split", &self.before_split.is_some())
            .finish_non_exhaustive()
    }
}

struct Recording {
    id: Uuid,
    last: Option<TrackPoint>,
}

struct Core {
    /// Anchor watch, Boat GPS and MOB are kept here, never in `store`.
    /// `Waiting` while the file is locked (every write then fails).
    safety: SafetySlot,
    /// The safety state was lost (file missing, damaged or locked at open):
    /// the `StateLost` MOB and the anchor strip stand for it.
    safety_lost: bool,
    /// A damaged safety file was moved aside in this run and its new file
    /// could not be opened yet, so the loss is not recorded in any file.
    /// The merge records it when the file opens.
    safety_bad_kept: bool,
    /// The user (or a MOB press) changed route following in this run: a
    /// stored route from a safety file that opens late is older than that.
    follow_touched: bool,
    /// Routes deleted while the safety file was locked: a stored `follow`
    /// or `follow_suspended` naming one is deleted when the file opens.
    deleted_routes: Vec<Uuid>,
    /// The track that records during the MOB, as kept in the safety file.
    mob_track: Option<MobTrack>,
    /// `mob_track` is not in the safety file yet.
    mob_track_dirty: bool,
    /// The tick does not try to save it again before this time.
    mob_track_next_retry: Option<DateTime<Utc>>,
    /// An ended track (and what it displaced) that a newer `mob_track` has
    /// replaced: main may still name it, and it is not taken up again.
    mob_track_ended: Option<(Uuid, Option<Uuid>)>,
    /// The person started or stopped a track in this run.
    track_touched: bool,
    /// `arm_anchor` or `disarm_anchor` ran in this run: a watch copied in
    /// late from an old file is then older than what the user did.
    anchor_touched: bool,
    /// False on a device that never runs the anchor watch
    /// (`EngineConfig::own_gps_portable`).
    anchor_allowed: bool,
    boat_gps: Option<bool>,
    anchor: AnchorWatch,
    /// Last anchor state sent as an event.
    anchor_sent: AnchorState,
    last_fix: Option<PositionFix>,
    /// Smooths speed and course of the displayed fixes, for display and the
    /// route ETA only. Raw fixes still feed the anchor watch, MOB and track.
    motion: MotionSmoother,
    /// The app is on screen (starts true).
    app_visible: bool,
    /// Last GPS request sent as an event.
    gps_sent: Option<GpsRequest>,
    /// Time between device fixes.
    fix_meter: FixIntervalMeter,
    /// When `last_fix` was received (the engine's clock).
    last_fix_at: Option<DateTime<Utc>>,
    /// When a fix that a track could record last came (the engine's clock),
    /// whether or not one was recording: see [`Engine::recording_paused`].
    last_recordable_at: Option<DateTime<Utc>>,
    /// `PositionOld` went out for this loss.
    position_old_sent: bool,
    /// Since when a position has been needed (a route followed, a MOB on)
    /// with none to show. Kept by [`Inner::note_missing`].
    missing_since: Option<DateTime<Utc>>,
    /// `PositionOld` went out for the missing position.
    missing_sent: bool,
    /// The latest fix from a device (not the simulator) and when it was
    /// received (the engine's clock, as the watches use): its `time` is the
    /// GPS date used when the clock is wrong. The receive time, never the
    /// fix's own time, tells how old it is.
    last_device_fix: Option<(PositionFix, DateTime<Utc>)>,
    /// The newest clock reading the engine has seen: a smaller one is a
    /// backward step.
    clock_seen: DateTime<Utc>,
    variation_source: VariationSource,
    /// A device fix has arrived since the watch was armed or the simulator
    /// was started: simulator fixes no longer reach the anchor watch.
    sim_latched_out: bool,
    /// Why the stored anchor watch could not be restored on open.
    anchor_restore_error: Option<String>,
    /// The restore error the last Anchor event went out with: a change is
    /// sent as an event even when the watch itself did not change.
    anchor_restore_sent: Option<String>,
    sim: Option<Simulator>,
    follower: Option<RouteFollower>,
    follow_status: Option<FollowStatus>,
    /// The last `follow` value tried for the safety file (saved or not): a
    /// new one is written only when the state differs, so a failed save is
    /// tried again at the next change, not at every fix.
    follow_last: Option<String>,
    /// A note about a route that came back after a restart.
    follow_note: Option<String>,
    /// A follow write or delete failed: the safety file may differ from
    /// the follower and the suspended route. `reconcile_follow` fixes it.
    follow_dirty: bool,
    /// The tick does not reconcile before this time.
    follow_next_retry: Option<DateTime<Utc>>,
    recording: Option<Recording>,
    mob: MobWatch,
    /// Last MOB state sent as an event.
    mob_sent: MobState,
    /// The MOB watch's own latch for simulator fixes (see the module docs).
    mob_sim_latched_out: bool,
    /// A device fix has arrived since the simulator was started.
    device_since_sim_start: bool,
    /// The route that was followed at the first press.
    suspended: Option<RouteFollower>,
    /// The variation at the boat's latest MOB-path position, so a MOB state
    /// can be built under `core` without the model lock.
    mob_var: Option<(LatLon, Variation)>,
    /// How many times the MOB side has started or taken up a track (see
    /// `start_track`).
    mob_track_seq: u64,
    /// Why the last MOB save failed (shown by the app); `None` when saved.
    mob_save_error: Option<String>,
    /// The tick does not try the failed save again before this time.
    mob_next_save_retry: Option<DateTime<Utc>>,
    /// Counts MOB ticks (see `MobActive::tick_seq`); only `tick_mob` moves it.
    mob_tick_seq: u64,
    /// The MOB was restored from a readable saved setting.
    mob_restored: bool,
    /// The saved MOB was unreadable and the `mob` key still holds that
    /// JSON: it is only replaced once the copy exists and there is a mark to
    /// save, or by a clear.
    mob_state_lost: bool,
    /// Why the saved MOB could not be restored on open.
    mob_restore_error: Option<String>,
    /// As `anchor_restore_sent`, for the MOB.
    mob_restore_sent: Option<String>,
    /// The unreadable JSON still held by the `mob` key (state lost).
    mob_unreadable_json: Option<String>,
    /// The setting that holds (or will hold) a copy of that JSON; `None`
    /// when the search for a free one failed (it is then redone). Never a
    /// key that holds a different copy.
    mob_unreadable_key: Option<String>,
    /// The copy has been written. Until then `mob` is never overwritten:
    /// it holds the only copy.
    mob_unreadable_copied: bool,
    /// The old MOB backup file (`mob_sidecar.rs`). Only read, and removed.
    mob_sidecar: PathBuf,
    /// The MOB was restored from that file, which still exists: the first
    /// successful save removes it.
    mob_sidecar_pending: bool,
    /// Rises on every MOB change (press, a fix for a pending mark, move,
    /// target, silence, a restore, a clear). `clear_mob` uses it to see that
    /// the MOB moved while it wrote main.
    mob_gen: u64,
}

impl Core {
    /// Note the clock reading `now`. On a backward step every receive time
    /// kept here moves back by the step, as the watches do for theirs, so a
    /// fix received minutes ago still looks minutes old.
    fn rebase(&mut self, now: DateTime<Utc>) {
        if now < self.clock_seen {
            let step = self.clock_seen - now;
            if let Some((_, received_at)) = &mut self.last_device_fix {
                *received_at -= step;
            }
            self.last_fix_at = self.last_fix_at.map(|t| t - step);
            self.last_recordable_at = self.last_recordable_at.map(|t| t - step);
            self.missing_since = self.missing_since.map(|t| t - step);
            self.mob_next_save_retry = self.mob_next_save_retry.map(|t| t - step);
            self.follow_next_retry = self.follow_next_retry.map(|t| t - step);
        }
        self.clock_seen = now;
    }

    /// The displayed fix has had no successor for [`POSITION_OLD_AFTER`].
    fn position_is_old(&mut self, now: DateTime<Utc>) -> bool {
        self.rebase(now);
        self.last_fix_at
            .is_some_and(|t| now - t >= POSITION_OLD_AFTER)
    }

    /// There has been no position at all for [`POSITION_OLD_AFTER`] while
    /// one was needed.
    fn position_is_missing(&mut self, now: DateTime<Utc>) -> bool {
        self.rebase(now);
        self.missing_since
            .is_some_and(|t| now - t >= POSITION_OLD_AFTER)
    }
}

/// The part of the map on screen, for [`Engine::charts_here`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewArea {
    pub centre: LatLon,
    pub bounds: dhruva_core::Bounds,
    pub z: u8,
}

/// One chart in the "Charts on screen" list.
#[derive(Clone, Debug)]
pub struct ChartHere {
    pub info: ChartInfo,
    pub state: ChartHereState,
    /// The folder the chart is in (its file's parent), and its name.
    pub folder: PathBuf,
    pub folder_name: String,
    /// How many charts that folder holds, listed here or not.
    pub folder_total: u32,
    /// A `type=overlay` pack: drawn on top of the other charts.
    pub on_top: bool,
    /// The town nearest the chart's middle; `None` when none is near, and
    /// for a CM93 set or a chart covering a large area.
    pub place: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartHereState {
    /// Drawn at this zoom.
    On,
    /// On, but drawn only closer in.
    ZoomIn,
    /// Switched off (or hidden in Settings).
    Off,
}

/// Why the map may show no chart at a point: see [`Engine::view_coverage`].
#[derive(Clone, Debug, PartialEq)]
pub enum ViewCoverage {
    /// A chart that is on draws there at this zoom.
    Shown,
    /// Charts that are on cover the point, but draw only from `zoom` in:
    /// the first chart drawn there is in `folder`, whose charts that are on
    /// span `bounds`.
    ZoomIn {
        zoom: u8,
        folder: PathBuf,
        folder_name: String,
        bounds: dhruva_core::Bounds,
    },
    /// Every chart that touches the view is switched off: their folders
    /// and names, in path order.
    Off { folders: Vec<(PathBuf, String)> },
    /// No chart of the active group covers the point.
    Nothing,
}

/// The first zoom at which a chart is expected under the middle of the view:
/// see [`Engine::chart_card`]. At zoom 10 the screen is about 1:575,000 at
/// the equator (a phone shows some 20 to 35 nm across): coastal charts are
/// about this scale or closer. Further out, an empty middle of the view is
/// most often just open sea.
pub const CHART_EXPECTED_ZOOM: u8 = 10;

/// The card at the top of a chart with nothing to show but the base map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartCard {
    /// No chart is loaded at all.
    NoCharts,
    /// Charts are loaded, but none covers the middle of the view.
    NoChartHere,
}

/// The chart folder a chart belongs to: the deepest of `folders` (the
/// automatic groups' folders) that holds it, so the charts of a set with a
/// folder per cell share one; else its file's parent.
fn folder_of(folders: &[PathBuf], path: &Path) -> PathBuf {
    folders
        .iter()
        .filter(|f| path.starts_with(f))
        .max_by_key(|f| f.components().count())
        .cloned()
        .unwrap_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default())
}

/// The folder [`Engine::charts_here`] lists the chart at `path` under: as
/// [`folder_of`], but quick with many charts and folders.
fn holding_folder<'a>(known: &HashSet<&Path>, path: &'a Path) -> &'a Path {
    path.ancestors()
        .find(|a| known.contains(a))
        .or_else(|| path.parent())
        .unwrap_or(Path::new(""))
}

/// What the names of the chart folders depend on, besides the given ones:
/// worked out on each scan.
#[derive(Clone, Debug, Default)]
struct NameHints {
    /// A chart set's only chart folder, deeper than the set's: the set's
    /// folder, whose name it takes (one thing, one name).
    as_set: HashMap<PathBuf, PathBuf>,
    /// The folders that are some chart's chart folder.
    holding: HashSet<PathBuf>,
}

/// The name shown for chart folder `folder`: its set's when it is all the
/// set holds; else the one it was given, or its own. An "ENC_ROOT" (the
/// folder a NOAA zip unpacks to) says nothing, so it takes the name of the
/// folder round it.
fn shown_name(given: &HashMap<PathBuf, String>, hints: &NameHints, folder: &Path) -> String {
    if let Some(set) = hints.as_set.get(folder) {
        return shown_name(given, hints, set);
    }
    if let Some(n) = given.get(folder) {
        return n.clone();
    }
    let own = own_folder_name(folder);
    match folder.parent() {
        Some(p) if own.eq_ignore_ascii_case("ENC_ROOT") && p.file_name().is_some() => {
            let parent = shown_name(given, hints, p);
            // The parent has charts of its own: keep the two apart.
            if hints.holding.contains(p) {
                format!("{parent} (ENC)")
            } else {
                parent
            }
        }
        _ => own,
    }
}

/// The [`NameHints`] of `charts`. A chart set is a listed folder of `dirs`,
/// or a folder directly inside a `library` folder.
fn name_hints(
    dirs: &[PathBuf],
    library: &[PathBuf],
    folders: &[PathBuf],
    charts: &[&ChartInfo],
) -> NameHints {
    let library: Vec<PathBuf> = library.iter().map(|l| normalise(l)).collect();
    let listed: Vec<PathBuf> = dirs
        .iter()
        .map(|d| normalise(d))
        .filter(|d| !library.contains(d))
        .collect();
    let mut holding = HashSet::new();
    // Each parent directory once.
    let mut seen: HashSet<&Path> = HashSet::new();
    for c in charts {
        // A CM93 set's path is its own folder, not a file in one.
        if c.kind != ChartKind::Basemap
            && (c.kind == ChartKind::Cm93 || seen.insert(c.path.parent().unwrap_or(&c.path)))
        {
            holding.insert(folder_of(folders, &c.path));
        }
    }
    let mut sets: HashMap<PathBuf, Vec<&PathBuf>> = HashMap::new();
    for folder in &holding {
        let in_library = library.iter().filter_map(|l| {
            let first = folder.strip_prefix(l).ok()?.components().next()?;
            Some(l.join(first))
        });
        let set = listed
            .iter()
            .filter(|d| folder.starts_with(d))
            .cloned()
            .chain(in_library)
            .max_by_key(|d| d.components().count());
        if let Some(set) = set {
            sets.entry(set).or_default().push(folder);
        }
    }
    let as_set = sets
        .into_iter()
        .filter_map(|(set, held)| match held[..] {
            [only] if *only != set => Some((only.clone(), set)),
            _ => None,
        })
        .collect();
    NameHints { as_set, holding }
}

/// A folder's own name: its last part.
fn own_folder_name(folder: &Path) -> String {
    folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.to_string_lossy().into_owned())
}

/// What [`Charts::ranks_and_bands`] works out: each chart's rank, each
/// drawable folder's rank, and the bands (`vector`, charts), top first.
type Ranked = (
    HashMap<PathBuf, u32>,
    HashMap<PathBuf, u32>,
    Vec<(bool, HashSet<PathBuf>)>,
);

/// One layer of the chart drawing: a run of folders that draw as one
/// family. Top first in [`Engine::chart_bands`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChartBand {
    /// ENCs and CM93 sets, drawn by the app from draw lists; else raster
    /// charts (KAPs, packs), drawn into tiles.
    pub vector: bool,
}

struct Charts {
    dirs: Vec<PathBuf>,
    renderer: Arc<TileRenderer>,
    catalog: Arc<Catalog>,
    errors: Vec<(PathBuf, String)>,
    /// Moves with every change of what is drawn: a chart set installed,
    /// a quilt setting or the S-52 settings changed. Keys the draw-list
    /// cache.
    generation: u64,
    /// A chart scan has been installed (by `set_chart_dirs` or the first
    /// scan); the first scan's result is dropped if one has.
    scanned: bool,
    /// Quilt settings: the renderer is rebuilt from these and the catalog
    /// whenever either changes.
    detail: i8,
    /// The active group (`None`: all charts), as last saved.
    group: Option<ChartGroup>,
    /// The automatic groups switch (saved as `chart_groups_auto`).
    auto_on: bool,
    /// One group per chart folder, rebuilt on each install; empty while
    /// `auto_on` is off.
    auto: Vec<ChartGroup>,
    /// The platform limits what the app may read (`EngineConfig`).
    storage_limited: bool,
    /// The app's own Charts folders: always readable, so never "limited".
    library: Vec<PathBuf>,
    /// Charts folders the platform gave before but not now (an SD card
    /// that is out): each scan names them as unreadable.
    library_out: Vec<PathBuf>,
    /// The saved automatic group that is not active because its folder
    /// could not be read. Made active again by the next scan that has it.
    /// Cleared by any pick.
    pending_auto: Option<String>,
    /// The stored switched-off charts or hidden charts could not be
    /// parsed. That value is kept: the tidy does not write over it.
    off_unreadable: bool,
    hidden_unreadable: bool,
    /// Charts that were on in a catalog of this run (or the saved chart
    /// list): one that comes back is not new.
    seen_on: HashSet<PathBuf>,
    /// What the scan of the catalog could not read, files and folders.
    scan_errors: Vec<PathBuf>,
    /// The last group notice, until taken.
    notice: Option<GroupNotice>,
    /// What clearing the old chart settings has to say, until taken.
    chart_notices: BTreeSet<ChartNotice>,
    /// The folders the installed catalog was scanned from.
    scanned_dirs: Vec<PathBuf>,
    /// `off` holds new files that are not saved yet.
    off_unsaved: bool,
    hidden: HashSet<PathBuf>,
    /// The first scan has finished (installed or dropped), its event has
    /// been sent and its prepared cells pruned.
    first_scan_done: bool,
    /// The S-52 display settings, as last saved.
    s52: S52Settings,
    /// Why the S-52 settings in use may not be the saved ones: unreadable,
    /// the data file can't be used, or it was replaced. Cleared by a save
    /// that confirms the depths, or when the file opens and has them.
    s52_restore_error: Option<String>,
    /// Encoded draw lists of vector tiles; an empty list means "no ENC in
    /// this tile". Bounded by bytes (`DRAW_LIST_CACHE_BYTES`).
    vectors: DrawListCache,
    /// Vector charts that scanned well but could no longer be loaded (a
    /// card pulled, a file damaged). Left out of the quilt like hidden
    /// charts, so a raster chart or the base map shows where they were
    /// instead of an empty sea; listed in `errors`. Forgotten by the next
    /// scan. Bounded by the catalog.
    failed_cells: HashSet<PathBuf>,
    /// Charts and packs the user switched off, as saved (`KEY_CHARTS_OFF`).
    /// Every other chart shows. Kept for paths not in the catalog (a card
    /// pulled), like `hidden`; bounded by what the user switched.
    off: HashSet<PathBuf>,
    /// Names the user gave chart folders (`KEY_FOLDER_NAMES`).
    folder_names: HashMap<PathBuf, String>,
    name_hints: NameHints,
    /// The saved folder order (`KEY_FOLDER_ORDER`), as stored: it may name
    /// folders that are not there now.
    folder_order: Vec<PathBuf>,
    /// The draw bands, top first, as [`Charts::chart_bands`] says; the
    /// renderer's `render_band_png` takes them by index.
    bands: Vec<Band>,
    band_kinds: Vec<ChartBand>,
    /// Each folder that can draw, with its place among them (0 on top).
    folder_rank: HashMap<PathBuf, u32>,
    /// The chart folders (the automatic groups' folders, made whether or
    /// not those groups are on); see [`folder_of`]. Rebuilt on each install.
    folders: Vec<PathBuf>,
    /// How many charts each folder of [`Engine::charts_here`] holds.
    folder_totals: HashMap<PathBuf, u32>,
    /// CM93 cells reported as bad, per set root: what is listed and what
    /// was seen (see [`Charts::cm93_cells_bad`]). Bounded; cleared by the
    /// next scan.
    cm93_bad: HashMap<PathBuf, Cm93Bad>,
}

/// What has been reported of one CM93 set's bad cells.
#[derive(Clone, Default)]
struct Cm93Bad {
    /// Cells already reported (at most [`CM93_BAD_SEEN_MAX`]).
    seen: HashMap<PathBuf, BadCell>,
    /// Cell lines in `errors`.
    listed: usize,
    /// Cells beyond the listed ones.
    more: usize,
}

/// Bad CM93 cells listed in the chart errors, per set; the rest are one
/// line, `and {n} more CM93 cells`.
const CM93_BAD_LISTED_MAX: usize = 200;
/// Bad cell paths remembered per set to list none twice. A set keeps 1,024
/// itself, and may report again past that.
const CM93_BAD_SEEN_MAX: usize = 4096;
/// Largest offset, ground metres, on each axis.
const CM93_OFFSET_MAX_M: f64 = 10_000.0;
/// Settings key prefix of a set's offsets; the set's id follows.
const KEY_CM93_OFFSETS: &str = "cm93_offsets/";

/// One bad CM93 cell as met.
#[derive(Clone)]
struct BadCell {
    /// The file when it failed, to see whether it has changed since.
    stamp: Option<FileStamp>,
    /// Why, for a cell with its own line in the errors.
    why: Option<String>,
}

/// Size and modified time.
type FileStamp = (u64, Option<std::time::SystemTime>);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let m = std::fs::metadata(path).ok()?;
    Some((m.len(), m.modified().ok()))
}

/// What drawing found wrong and a new scan has not put right (see
/// [`recheck`]).
#[derive(Default)]
struct DrawErrors {
    /// The charts still failing, and their lines.
    charts: Vec<(PathBuf, String)>,
    cm93: HashMap<PathBuf, Cm93Bad>,
}

impl DrawErrors {
    fn lines(&self) -> Vec<(PathBuf, String)> {
        let mut lines = self.charts.clone();
        for (set, bad) in &self.cm93 {
            let mut cells: Vec<_> = bad
                .seen
                .iter()
                .filter_map(|(p, c)| Some((p.clone(), c.why.clone()?)))
                .collect();
            cells.sort();
            lines.extend(cells);
            if bad.more > 0 {
                lines.push((set.clone(), format!("and {} more CM93 cells", bad.more)));
            }
        }
        lines
    }
}

/// The problems found by drawing (`failed` chart lines and `cm93` cells)
/// that still hold for the new scan's `catalog`. A chart still there is
/// read again, so one put right, or gone, is dropped. A CM93 cell stays
/// while its set is there and its file is unchanged. Reads files: called
/// with no lock held.
fn recheck(
    failed: Vec<(PathBuf, String)>,
    mut cm93: HashMap<PathBuf, Cm93Bad>,
    catalog: &Catalog,
) -> DrawErrors {
    let charts = failed
        .into_iter()
        .filter_map(|(path, old)| {
            let why = catalog.check_chart(&path)?.err()?;
            let wrapper = if old.starts_with(VECTOR_FAILED) {
                VECTOR_FAILED
            } else {
                OPEN_FAILED
            };
            Some((path, format!("{wrapper}{why}")))
        })
        .collect();
    // Those are listed here: not to be reported again by the next draw.
    catalog.take_open_failures();
    let live: HashSet<PathBuf> = catalog
        .cm93_sets()
        .iter()
        .map(|s| s.info().path.clone())
        .collect();
    cm93.retain(|set, bad| {
        if !live.contains(set) {
            return false;
        }
        let (listed, more) = (&mut bad.listed, &mut bad.more);
        bad.seen.retain(|cell, c| {
            let same = c.stamp.is_some() && file_stamp(cell) == c.stamp;
            if !same {
                let n = if c.why.is_some() {
                    &mut *listed
                } else {
                    &mut *more
                };
                *n = n.saturating_sub(1);
            }
            same
        });
        !bad.seen.is_empty()
    });
    DrawErrors { charts, cm93 }
}

/// Bad cells of CM93 sets met in one piece of work: (set root, cell, why).
type Cm93BadCells = Vec<(PathBuf, PathBuf, String)>;

impl Charts {
    /// Charts the drawing leaves out: hidden in Settings, failed to load,
    /// and switched off.
    fn effective_hidden(&self) -> HashSet<PathBuf> {
        let mut h: HashSet<PathBuf> = self.hidden.union(&self.failed_cells).cloned().collect();
        h.extend(self.off.iter().cloned());
        h
    }

    /// The automatic groups take the names the user gave their folders.
    fn name_auto_groups(&mut self) {
        let (names, hints) = (&self.folder_names, &self.name_hints);
        let named = |g: &mut ChartGroup| {
            if let Some(e) = g.elements.first() {
                g.name = shown_name(names, hints, &e.path);
            }
        };
        self.auto.iter_mut().for_each(named);
        if let Some(g) = self
            .group
            .as_mut()
            .filter(|g| auto_group_ids::is_auto(&g.id))
        {
            named(g);
        }
    }

    /// The catalog's charts (no base maps) in folder `folder`.
    fn charts_in_folder(&self, folder: &Path) -> Vec<PathBuf> {
        self.catalog
            .charts()
            .into_iter()
            .filter(|i| i.kind != ChartKind::Basemap && folder_of(&self.folders, &i.path) == folder)
            .map(|i| i.path.clone())
            .collect()
    }

    /// Rebuild the renderer from the catalog and the current settings.
    /// Cells that failed to load are left out as if hidden (never saved as
    /// hidden).
    fn rebuild(&mut self) {
        self.rebuild_quilts();
        self.drawing_changed();
    }

    /// The renderer, from the current state.
    fn rebuild_quilts(&mut self) {
        let (rank, folder_rank, bands) = self.ranks_and_bands();
        // Until the user has dragged, no ranks: every rank rule is as before.
        let rank = if self.folder_order.is_empty() {
            HashMap::new()
        } else {
            rank
        };
        let settings = |hidden| QuiltSettings {
            detail: self.detail,
            group: self.group.clone(),
            hidden,
            rank: rank.clone(),
        };
        let renderer = Arc::new(TileRenderer::new(
            self.catalog.clone(),
            settings(self.effective_hidden()),
        ));
        self.renderer = renderer;
        self.folder_rank = folder_rank;
        self.band_kinds = bands
            .iter()
            .map(|(vector, _)| ChartBand { vector: *vector })
            .collect();
        let last = bands.len().saturating_sub(1);
        self.bands = bands
            .into_iter()
            .enumerate()
            .map(|(i, (_, charts))| Band {
                charts,
                with_base: i == last,
            })
            .collect();
    }

    /// What each chart folder holds, for the default order: every folder
    /// with a chart in the catalog (base maps are not charts).
    fn folder_facts(&self) -> Vec<FolderFacts> {
        let (overlays, _) = self.catalog.split_overlay_paths();
        let mut by: BTreeMap<PathBuf, FolderFacts> = BTreeMap::new();
        for i in self.catalog.charts() {
            if i.kind == ChartKind::Basemap {
                continue;
            }
            let path = folder_of(&self.folders, &i.path);
            let f = by.entry(path.clone()).or_insert_with(|| FolderFacts {
                path,
                has_overlay_pack: false,
                has_enc: false,
                has_kap: false,
                has_cm93: false,
                best_scale: u32::MAX,
            });
            f.has_overlay_pack |= i.kind == ChartKind::MbTiles && overlays.contains(&i.path);
            f.has_enc |= i.kind == ChartKind::Enc;
            f.has_kap |= i.kind == ChartKind::Bsb;
            f.has_cm93 |= i.kind == ChartKind::Cm93;
            f.best_scale = f.best_scale.min(i.scale);
        }
        by.into_values().collect()
    }

    /// The order of every chart folder, drawable or not, top first.
    fn effective_folder_order(&self) -> Vec<PathBuf> {
        effective_order(&self.folder_order, &self.folder_facts())
    }

    /// Whether the drawing can use chart `i`: in the active group, not
    /// hidden, failed or switched off. Where it is is not asked.
    fn can_draw(&self, i: &ChartInfo) -> bool {
        i.kind != ChartKind::Basemap
            && !self.hidden.contains(&i.path)
            && !self.failed_cells.contains(&i.path)
            && !self.off.contains(&i.path)
            && self
                .group
                .as_ref()
                .is_none_or(|g| dhruva_charts::quilt::in_group(&i.path, g))
    }

    /// The rank of each chart (its folder's place among the folders that
    /// can draw, 0 on top) and the draw bands, top first: `(vector, charts)`.
    ///
    /// With no saved order the bands are today's three: overlay packs
    /// (left out when there are none), then every ENC and CM93 set (left out
    /// when there are none), then every other chart with the base map.
    ///
    /// With a saved order, a folder's ENCs and CM93 sets are a vector part
    /// above its other charts, and runs of one family merge. An overlay
    /// pack's raster part merges only with another overlay-only part. The
    /// lowest band is a raster band (one is added when the lowest is
    /// vector, or when there is no chart at all); only that one draws the
    /// base maps.
    fn ranks_and_bands(&self) -> Ranked {
        let (overlays, _) = self.catalog.split_overlay_paths();
        let mut in_folder: HashMap<PathBuf, Vec<ChartInfo>> = HashMap::new();
        for i in self.catalog.charts() {
            if self.can_draw(i) {
                in_folder
                    .entry(folder_of(&self.folders, &i.path))
                    .or_default()
                    .push(i.clone());
            }
        }
        let is_vector = |i: &ChartInfo| matches!(i.kind, ChartKind::Enc | ChartKind::Cm93);
        let mut rank: HashMap<PathBuf, u32> = HashMap::new();
        let mut folder_rank: HashMap<PathBuf, u32> = HashMap::new();
        let mut at = 0u32;
        for folder in self.effective_folder_order() {
            let Some(charts) = in_folder.get(&folder) else {
                continue;
            };
            rank.extend(charts.iter().map(|i| (i.path.clone(), at)));
            folder_rank.insert(folder, at);
            at += 1;
        }
        if self.folder_order.is_empty() {
            let all = || in_folder.values().flatten();
            let set = |f: &dyn Fn(&ChartInfo) -> bool| -> HashSet<PathBuf> {
                all().filter(|i| f(i)).map(|i| i.path.clone()).collect()
            };
            let overlay = set(&|i| overlays.contains(&i.path));
            let vector = set(&|i| is_vector(i));
            let rest = set(&|i| !is_vector(i) && !overlays.contains(&i.path));
            let mut bands = Vec::new();
            if !overlay.is_empty() {
                bands.push((false, overlay));
            }
            if !vector.is_empty() {
                bands.push((true, vector));
            }
            bands.push((false, rest));
            return (rank, folder_rank, bands);
        }
        // (vector, overlay class, charts). Overlay class of a raster part:
        // 0 no overlay pack, 1 overlay packs among others (never merges),
        // 2 overlay packs only.
        let mut bands: Vec<(bool, u8, HashSet<PathBuf>)> = Vec::new();
        for folder in self.effective_folder_order() {
            let Some(charts) = in_folder.get(&folder) else {
                continue;
            };
            for vector in [true, false] {
                let part: Vec<&ChartInfo> =
                    charts.iter().filter(|i| is_vector(i) == vector).collect();
                if part.is_empty() {
                    continue;
                }
                let n = part.iter().filter(|i| overlays.contains(&i.path)).count();
                let class = match n {
                    0 => 0u8,
                    n if n == part.len() => 2,
                    _ => 1,
                };
                let paths = part.iter().map(|i| i.path.clone());
                match bands.last_mut() {
                    Some((v, c, set)) if *v == vector && *c == class && class != 1 => {
                        set.extend(paths)
                    }
                    _ => bands.push((vector, class, paths.collect())),
                }
            }
        }
        let mut bands: Vec<(bool, HashSet<PathBuf>)> =
            bands.into_iter().map(|(v, _, s)| (v, s)).collect();
        if bands.last().is_none_or(|(vector, _)| *vector) {
            bands.push((false, HashSet::new()));
        }
        (rank, folder_rank, bands)
    }

    /// Record that the vector chart at `path` could not be loaded: listed
    /// in the chart errors and left out of the quilt. True when it is new
    /// (the caller then sends `ChartsChanged`).
    fn cell_failed(&mut self, path: &Path, why: String) -> bool {
        if !self.failed_cells.insert(path.to_path_buf()) {
            return false;
        }
        self.errors
            .push((path.to_path_buf(), format!("{VECTOR_FAILED}{why}")));
        self.rebuild();
        true
    }

    /// Record that the chart at `path`, from the saved chart list, could
    /// not be opened when drawn: listed in the chart errors and left out
    /// of the quilt. True when it is new.
    fn chart_failed(&mut self, path: &Path, why: String) -> bool {
        if !self.failed_cells.insert(path.to_path_buf()) {
            return false;
        }
        self.errors
            .push((path.to_path_buf(), format!("{OPEN_FAILED}{why}")));
        self.rebuild();
        true
    }

    /// Record the cells that could not be loaded for work done at chart
    /// generation `generation` (see [`Charts::cell_failed`]). Only against
    /// the chart set it was done with: a rescan or a settings change since
    /// may have fixed or dropped the cell, and later work tries it again.
    /// True when any is new. Every newly failed cell counts (no
    /// short-circuit).
    fn cells_failed(&mut self, generation: u64, failed: Vec<(PathBuf, String)>) -> bool {
        if self.generation != generation {
            return false;
        }
        failed
            .into_iter()
            .fold(false, |new, (path, why)| self.cell_failed(&path, why) | new)
    }

    /// Record CM93 cells that failed to load, for work done with sets of
    /// the current catalog (a report from a set a rescan has replaced is
    /// dropped). Each cell is listed once, as `(cell path, "CM93 cell
    /// skipped: {why}")`; after [`CM93_BAD_LISTED_MAX`] lines for one set
    /// there is one line `(set root, "and {n} more CM93 cells")`, updated
    /// in place. These cells never join `failed_cells`: the set stays in
    /// the quilt. True when anything is new (the caller then sends
    /// `ChartsChanged`).
    ///
    /// Not gated by the chart generation: a set reports a cell once, and
    /// an offset save in between must not lose that report.
    fn cm93_cells_bad(&mut self, list: Cm93BadCells) -> bool {
        let live: HashSet<PathBuf> = self
            .catalog
            .cm93_sets()
            .iter()
            .map(|s| s.info().path.clone())
            .collect();
        let mut new = false;
        for (set, cell, why) in list {
            if !live.contains(&set) {
                continue;
            }
            let bad = self.cm93_bad.entry(set.clone()).or_default();
            // Past the memory of seen cells a repeat cannot be told from a
            // new cell: it is dropped (the count is then short).
            if bad.seen.contains_key(&cell) || bad.seen.len() >= CM93_BAD_SEEN_MAX {
                continue;
            }
            let listed = bad.listed < CM93_BAD_LISTED_MAX;
            let seen = BadCell {
                stamp: file_stamp(&cell),
                why: listed.then(|| format!("{CM93_SKIPPED}{why}")),
            };
            bad.seen.insert(cell.clone(), seen);
            new = true;
            if listed {
                bad.listed += 1;
                self.errors.push((cell, format!("{CM93_SKIPPED}{why}")));
            } else {
                bad.more += 1;
                let line = format!("and {} more CM93 cells", bad.more);
                let existing = self.errors.iter_mut().find(|(p, m)| {
                    *p == set && m.starts_with("and ") && m.ends_with(" more CM93 cells")
                });
                match existing {
                    Some(e) => e.1 = line,
                    None => self.errors.push((set, line)),
                }
            }
        }
        new
    }

    /// What is drawn has changed: cached draw lists are stale.
    fn drawing_changed(&mut self) {
        self.generation += 1;
        self.vectors.clear();
    }

    /// The problems drawing has found so far, for [`recheck`].
    fn draw_errors(&self) -> (Vec<(PathBuf, String)>, HashMap<PathBuf, Cm93Bad>) {
        let failed = self
            .errors
            .iter()
            .filter(|(p, m)| {
                self.failed_cells.contains(p)
                    && (m.starts_with(VECTOR_FAILED) || m.starts_with(OPEN_FAILED))
            })
            .cloned()
            .collect();
        (failed, self.cm93_bad.clone())
    }

    /// Install a scan's result: swap the catalog and rebuild the quilts
    /// and the automatic groups. Slow on a large chart set, so called with
    /// `charts` held and NOT `core` (the anchor tick and `push_fix` take
    /// `core`). An active automatic group that is still there is refreshed
    /// to its new charts; deciding about one that is not is
    /// `settle_after_install`. `pause` is the test hook that stalls the
    /// install here.
    fn install(
        &mut self,
        catalog: Arc<Catalog>,
        errors: Vec<(PathBuf, String)>,
        drawn: DrawErrors,
        pause: Option<&(dyn Fn() + Send + Sync)>,
    ) {
        let old = std::mem::replace(&mut self.catalog, catalog);
        self.seen_on.extend(
            old.charts()
                .into_iter()
                .filter(|i| i.kind != ChartKind::Basemap && !self.off.contains(&i.path))
                .map(|i| i.path.clone()),
        );
        let missed = std::mem::replace(
            &mut self.scan_errors,
            errors.iter().map(|(p, _)| p.clone()).collect(),
        );
        self.errors = errors;
        self.errors.extend(drawn.lines());
        // Still failing: left out, as when drawing found them.
        self.failed_cells = drawn.charts.into_iter().map(|(p, _)| p).collect();
        self.cm93_bad = drawn.cm93;
        self.scanned = true;
        self.rebuild_auto();
        // Before the quilts are built, so no frame shows them.
        let fresh = chart_tidy::new_in_off_folders(
            &old.charts(),
            &self.catalog.charts(),
            &self.off,
            &self.seen_on,
            &missed,
            |p| folder_of(&self.folders, p),
        );
        self.off_unsaved |= !fresh.is_empty();
        self.off.extend(fresh);
        if let Some(g) = self
            .group
            .as_ref()
            .filter(|g| auto_group_ids::is_auto(&g.id))
            .and_then(|g| self.auto.iter().find(|a| a.id == g.id))
        {
            self.group = Some(g.clone());
        }
        if let Some(pause) = pause {
            pause();
        }
        self.rebuild();
    }

    /// Show `catalog` (the saved chart list and the built-in base map)
    /// before the first scan ends. As `install`, but the scan is not done:
    /// `scanned` stays false, so the first scan still installs, and no
    /// group is settled.
    fn install_early(&mut self, catalog: Arc<Catalog>, errors: Vec<(PathBuf, String)>) {
        self.catalog = catalog;
        self.scan_errors = errors.iter().map(|(p, _)| p.clone()).collect();
        self.errors = errors;
        self.failed_cells.clear();
        self.cm93_bad.clear();
        self.rebuild_auto();
        if let Some(g) = self
            .group
            .as_ref()
            .filter(|g| auto_group_ids::is_auto(&g.id))
            .and_then(|g| self.auto.iter().find(|a| a.id == g.id))
        {
            self.group = Some(g.clone());
        }
        self.rebuild();
    }

    /// After `install`: settle the active group against the new scan (see
    /// `settle_auto_group`), and rebuild if that changed it. Called with
    /// `data` (`store`) and `charts` both held, `data` first. Reads the
    /// active group now, so a pick made since the install is left alone.
    /// Returns what could not be saved (also listed in `errors`).
    fn settle_after_install(
        &mut self,
        unreadable: &[PathBuf],
        store: &Store,
        db_path: &Path,
    ) -> Vec<(PathBuf, String)> {
        let before = self.group.clone();
        let extra = self.settle_auto_group(unreadable, store, db_path);
        self.errors.extend(extra.iter().cloned());
        if self.group != before {
            self.rebuild();
        }
        extra
    }

    /// After a scan has ended and the group is settled: if any of the old
    /// chart settings (folder order, group, automatic groups switch, hidden
    /// charts) is saved, save what they showed as switched-off charts and
    /// clear them, in one step. Nothing changes if the save fails; the next
    /// scan tries again. Also saves new files that started off. Called with
    /// `data` (`store`) and `charts` both held, `data` first. Returns what
    /// could not be saved (also listed in `errors`).
    ///
    /// Nothing is cleared while a group waits for its folder
    /// (`pending_auto`), or over switches that could not be read.
    fn tidy_after_scan(&mut self, store: &Store, db_path: &Path) -> Vec<(PathBuf, String)> {
        // A catalog of other folders (main opened late) would miss charts.
        if self.scanned_dirs != self.dirs {
            return Vec::new();
        }
        let wait = self.pending_auto.is_some() || self.off_unreadable;
        let saved = [
            KEY_FOLDER_ORDER,
            KEY_GROUP_ACTIVE,
            KEY_GROUPS_AUTO,
            KEY_HIDDEN,
        ]
        .iter()
        .filter(|k| !(self.hidden_unreadable && **k == KEY_HIDDEN))
        .try_fold(false, |any, k| {
            Ok::<_, EngineError>(any || (!wait && store.get_setting(k)?.is_some()))
        });
        let result = match saved {
            Err(e) => Err(e),
            Ok(true) => {
                let tidy = chart_tidy::tidy(
                    &self.catalog.charts(),
                    &self.off,
                    &self.hidden,
                    self.group.as_ref(),
                    &self.folder_order,
                );
                store
                    .tidy_charts(&tidy.off, self.hidden_unreadable)
                    .map(|()| {
                        self.off_unsaved = false;
                        self.tidied(tidy);
                        self.rebuild();
                    })
            }
            Ok(false) if self.off_unsaved && !self.off_unreadable => {
                let mut list: Vec<&PathBuf> = self.off.iter().collect();
                list.sort();
                serde_json::to_string(&list)
                    .map_err(|e| EngineError::Store(e.to_string()))
                    .and_then(|json| store.set_setting(KEY_CHARTS_OFF, &json))
                    .map(|()| self.off_unsaved = false)
            }
            Ok(false) => Ok(()),
        };
        let Err(e) = result else { return Vec::new() };
        let line = (
            db_path.to_path_buf(),
            format!("could not save the chart settings: {e}"),
        );
        self.errors.push(line.clone());
        vec![line]
    }

    /// Take up a saved `tidy`: its charts are off, the old settings gone.
    /// The caller rebuilds.
    fn tidied(&mut self, tidy: chart_tidy::Tidy) {
        self.off.extend(tidy.off);
        self.chart_notices.extend(tidy.notices);
        self.hidden.clear();
        self.folder_order.clear();
        self.group = None;
        self.pending_auto = None;
        self.auto_on = true;
        self.rebuild_auto();
    }

    /// Whether the scan could not see folder `folder`: a folder it could
    /// not read is at, above or below it, or the platform limits reading,
    /// the folder is a chart folder (or under one) and nothing of it was
    /// found. Only asked of a group that has no charts left: a folder that
    /// can never be read below one that has charts does not count.
    fn folder_unreadable(&self, folder: &Path, unreadable: &[PathBuf]) -> bool {
        let folder = normalise(folder);
        unreadable
            .iter()
            .map(|u| normalise(u))
            .any(|u| folder.starts_with(&u) || u.starts_with(&folder))
            || (self.storage_limited
                && self.dirs.iter().any(|d| {
                    let d = normalise(d);
                    // The Charts folders are the app's own: always readable.
                    !d.as_os_str().is_empty()
                        && !self.library.iter().any(|l| d.starts_with(normalise(l)))
                        && folder.starts_with(&d)
                })
                && !self
                    .catalog
                    .charts()
                    .iter()
                    .any(|c| c.kind != ChartKind::Basemap && c.path.starts_with(&folder)))
    }

    /// After an install: an active automatic group whose folder could not
    /// be read is put aside (kept saved) and one that is gone is dropped
    /// (saved); a group put aside comes back when the scan has it again.
    /// A hand-made group or All charts is left alone.
    fn settle_auto_group(
        &mut self,
        unreadable: &[PathBuf],
        store: &Store,
        db_path: &Path,
    ) -> Vec<(PathBuf, String)> {
        let mut extra = Vec::new();
        if !self.auto_on {
            return extra;
        }
        let active_auto = self
            .group
            .as_ref()
            .filter(|g| auto_group_ids::is_auto(&g.id))
            .map(|g| (g.id.clone(), g.name.clone()));
        if let Some((id, name)) = active_auto {
            let Some(folder) = auto_group_ids::auto_group_folder(&id) else {
                return extra;
            };
            if self.repeats_all_charts(&folder) {
                // While another folder cannot be read it only seems to hold
                // every chart: the group stays.
                if unreadable.is_empty() {
                    // Not listed any more, and nothing on the chart changes:
                    // All charts, saved, without a notice.
                    self.group = None;
                    self.pending_auto = None;
                    forget_group(store, db_path, &mut extra);
                }
            } else if let Some(g) = self.auto.iter().find(|g| g.id == id) {
                // Still has charts: stays, whatever is unreadable below it.
                self.group = Some(g.clone());
            } else if self.folder_unreadable(&folder, unreadable) {
                self.group = None;
                self.pending_auto = Some(id);
                self.notice = Some(GroupNotice::Unreadable { name });
            } else {
                self.group = None;
                self.pending_auto = None;
                self.notice = Some(GroupNotice::Gone { name });
                forget_group(store, db_path, &mut extra);
            }
        } else if self.group.is_none()
            && let Some(id) = self.pending_auto.clone()
        {
            if auto_group_ids::auto_group_folder(&id).is_some_and(|f| self.repeats_all_charts(&f)) {
                // As above: only when every folder could be read.
                if unreadable.is_empty() {
                    self.pending_auto = None;
                    forget_group(store, db_path, &mut extra);
                }
            } else if let Some(g) = self.auto.iter().find(|g| g.id == id) {
                self.group = Some(g.clone());
                self.pending_auto = None;
            } else if auto_group_ids::auto_group_folder(&id)
                .is_some_and(|f| self.folder_unreadable(&f, unreadable))
            {
                // Still out of reach: wait for a better scan.
            } else {
                self.pending_auto = None;
                let name = auto_group_ids::auto_group_folder(&id)
                    .and_then(|f| f.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| id.clone());
                self.notice = Some(GroupNotice::Gone { name });
                forget_group(store, db_path, &mut extra);
            }
        }
        extra
    }

    /// Whether `folder` is the app's own Charts folder and holds every
    /// chart: a group of it would only be All charts again.
    fn repeats_all_charts(&self, folder: &Path) -> bool {
        let folder = normalise(folder);
        let mut charts = self
            .catalog
            .charts()
            .into_iter()
            .filter(|c| c.kind != ChartKind::Basemap)
            .peekable();
        self.library.iter().any(|l| normalise(l) == folder)
            && charts.peek().is_some()
            && charts.all(|c| c.path.starts_with(&folder))
    }

    /// Work out the automatic groups from the chart folders and the
    /// catalog.
    fn rebuild_auto(&mut self) {
        let dirs: Vec<PathBuf> = self
            .dirs
            .iter()
            .filter(|d| !d.as_os_str().is_empty())
            .cloned()
            .collect();
        let charts = self.catalog.charts();
        self.folders = dhruva_charts::auto_groups::chart_folders(&dirs, &charts);
        self.name_hints = name_hints(&dirs, &self.library, &self.folders, &charts);
        let known: HashSet<&Path> = self.folders.iter().map(PathBuf::as_path).collect();
        let mut totals: HashMap<&Path, u32> = HashMap::new();
        for c in charts.iter().filter(|c| c.kind != ChartKind::Basemap) {
            *totals.entry(holding_folder(&known, &c.path)).or_default() += 1;
        }
        self.folder_totals = totals
            .into_iter()
            .map(|(f, n)| (f.to_path_buf(), n))
            .collect();
        let mut auto = if self.auto_on {
            dhruva_charts::auto_groups::auto_groups(&dirs, &charts)
        } else {
            Vec::new()
        };
        auto.retain(|g| {
            !g.elements
                .first()
                .is_some_and(|e| self.repeats_all_charts(&e.path))
        });
        self.auto = auto;
        self.name_auto_groups();
    }
}

/// Save All charts as the active group; a failure goes in `extra`.
fn forget_group(store: &Store, db_path: &Path, extra: &mut Vec<(PathBuf, String)>) {
    if let Err(e) = store.delete_setting(KEY_GROUP_ACTIVE) {
        extra.push((
            db_path.to_path_buf(),
            format!("could not save the chart group: {e}"),
        ));
    }
}

/// One chart touching the view, for [`Engine::charts_here`].
struct Here {
    source: Arc<dyn ChartSource>,
    state: ChartHereState,
    /// Index into [`StackedHere::folders`].
    folder: usize,
    overlay: bool,
    /// For an older copy of an ENC cell: the copy used instead, and its
    /// folder.
    replaced_by: Option<(PathBuf, PathBuf)>,
}

/// What [`Engine::stacked_here`] finds.
struct StackedHere {
    /// Top drawn first, not yet by folder.
    charts: Vec<Here>,
    /// The folders of those charts, each once.
    folders: Vec<PathBuf>,
    /// What [`shown_name`] takes.
    names: (HashMap<PathBuf, String>, NameHints),
}

/// [`Engine::charts_under`] samples this many points across and down.
const UNDER_ACROSS: u32 = 12;
const UNDER_DOWN: u32 = 20;

/// A chart taller or wider than this has no place: its middle says nothing.
const MAX_PLACE_SPAN_DEG: f64 = 3.0;
/// The furthest a chart's place may be from its middle.
const MAX_PLACE_NM: f64 = 10.0;
/// Most chart places kept.
const MAX_PLACES_KEPT: usize = 20_000;

/// Chart middles (in thousandths of a degree) and the places found for them.
type PlaceCache = HashMap<(i32, i32), Option<&'static str>>;

/// The town nearest the chart's middle, when that says something.
fn chart_place(kept: &mut PlaceCache, info: &ChartInfo) -> Option<String> {
    let b = &info.bounds;
    if info.kind == ChartKind::Cm93
        || b.north - b.south > MAX_PLACE_SPAN_DEG
        || b.lon_span_deg() > MAX_PLACE_SPAN_DEG
    {
        return None;
    }
    let at = LatLon {
        lat: (b.south + b.north) / 2.0,
        lon: norm_lon(b.west + b.lon_span_deg() / 2.0),
    };
    let key = (
        (at.lat * 1000.0).round() as i32,
        (at.lon * 1000.0).round() as i32,
    );
    if kept.len() >= MAX_PLACES_KEPT && !kept.contains_key(&key) {
        kept.clear();
    }
    kept.entry(key)
        .or_insert_with(|| places::nearest_town(at, MAX_PLACE_NM))
        .map(str::to_owned)
}

/// The points of `view` that [`Engine::charts_under`] looks at: the middles
/// of an even grid on the screen.
fn sample_points(view: ViewArea) -> Vec<LatLon> {
    let z = view.z.min(22);
    let b = view.bounds;
    let px = |lat, lon| lonlat_to_world_px(LatLon { lat, lon }, z);
    let (west, top) = px(b.north, b.west);
    let (mut east, bottom) = px(b.south, b.east);
    if b.west > b.east {
        east += f64::from(1u32 << z) * 256.0;
    }
    let mut out = Vec::with_capacity((UNDER_ACROSS * UNDER_DOWN) as usize);
    for j in 0..UNDER_DOWN {
        let y = top + (bottom - top) * (f64::from(j) + 0.5) / f64::from(UNDER_DOWN);
        for i in 0..UNDER_ACROSS {
            let x = west + (east - west) * (f64::from(i) + 0.5) / f64::from(UNDER_ACROSS);
            out.push(world_px_to_lonlat(x, y, z));
        }
    }
    out
}

/// A path as chart paths are formed (folder joined with the entries found):
/// components only, so trailing slashes and `.` are gone. Purely lexical;
/// the file system is not touched.
fn normalise(p: &Path) -> PathBuf {
    p.components().collect()
}

fn normalise_group(g: &ChartGroup) -> ChartGroup {
    ChartGroup {
        id: g.id.clone(),
        name: g.name.trim().to_owned(),
        elements: g
            .elements
            .iter()
            .map(|e| GroupElement {
                path: normalise(&e.path),
                excluded: e.excluded.iter().map(|x| normalise(x)).collect(),
            })
            .collect(),
    }
}

struct ModelState {
    model: Arc<WmmModel>,
    info: ModelInfo,
}

/// Whether and why main is unavailable, as the app is told.
struct DataState {
    /// `None` while main is open.
    error: Option<DataStoreError>,
    /// The first try at opening main has ended (whatever it gave).
    tried: bool,
    /// The data-open thread has ended.
    finished: bool,
    /// For `take_data_notice`.
    notice: Option<String>,
}

/// The state of `data` until the first try at main ends.
fn opening_error() -> DataStoreError {
    DataStoreError {
        message: OPENING_MESSAGE.to_string(),
        can_start_new: false,
        cause: DataStoreCause::Opening,
    }
}

pub(crate) struct Inner {
    clock: Clock,
    /// Changes waiting for a person's yes (plugin design §9.5).
    drafts: Arc<crate::drafts::Drafts>,
    db_path: PathBuf,
    /// Where ENC cells are prepared (`data_dir/prepared`), and how many
    /// bytes of them are kept in memory.
    scan_options: ScanOptions,
    /// Where the built-in base map's files are written.
    builtin_dir: PathBuf,
    core: Mutex<Core>,
    /// The main data file. Lock order: `data`, then `core`. `core` is never
    /// held while this is taken, and `data` is never held with `aux`.
    data: Mutex<DataSlot>,
    /// A second connection to the same file, for track reads, lists and
    /// deletes and the length backfill, so they never hold `core`. Never
    /// take `core` while holding this guard. It is closed, and refuses with
    /// `DataUnavailable`, while `data` is unavailable.
    aux: Aux,
    /// The plugins' connection to main (see `EngineNav`).
    nav_db: Arc<Aux>,
    /// What the app is told about `data`, kept apart so that asking never
    /// waits for `data`. A leaf lock: nothing is taken under it.
    data_state: Mutex<DataState>,
    /// Signalled when `data_state` changes.
    data_cv: Condvar,
    /// The wait between tries at a locked main file, in milliseconds.
    data_retry_ms: AtomicU64,
    /// The wait between tries at a locked safety file, in milliseconds.
    safety_retry_ms: AtomicU64,
    /// Whether `core` holds the open safety store (false while waiting).
    /// A leaf lock.
    safety_up: Mutex<bool>,
    safety_up_cv: Condvar,
    /// Test hook: the data-open thread cannot use the safety file.
    data_thread_blind: bool,
    /// Test hook: `OpenHooks::before_chart_scan`.
    before_chart_scan: Option<InstallPause>,
    /// The magnetic model in use. Never held together with `core`.
    model: RwLock<ModelState>,
    /// Where the user's `WMM.COF` lives.
    model_path: PathBuf,
    charts: Mutex<Charts>,
    /// Places of charts already looked up ([`chart_place`]).
    places: Mutex<PlaceCache>,
    /// Signalled when `first_scan_done` is set.
    first_scan: Condvar,
    /// Held for a whole `set_chart_dirs` so two rescans do not interleave.
    rescan: Mutex<()>,
    /// The app's own Charts folders (`EngineConfig::library_dirs`), as the
    /// platform gives them now (see `Engine::set_library_dirs`). Read only
    /// through `library_dirs()`; never held across a scan or a copy.
    library: RwLock<Vec<PathBuf>>,
    /// Chart download jobs (see `crate::downloads`).
    pub(crate) downloads: Arc<crate::downloads::Downloads>,
    /// Staging folders a killed import left, found at open and deleted by
    /// the first scan thread (taken by `start_first_scan`).
    stale_staging: Mutex<Vec<PathBuf>>,
    /// The plan of an import that is planned and not started yet. Once it
    /// starts, the process-wide job (`crate::import_job`) owns it. Held only
    /// for a moment.
    import: Mutex<Option<OpenImport>>,
    /// The latest import moved into place, by id (see
    /// `Engine::import_report`). A leaf lock.
    import_report: Mutex<Option<(String, ImportReport)>>,
    /// Deletes of aborted new imports (see `Inner::delete_aborted`).
    import_deletes: Arc<ImportDeletes>,
    /// Held for a whole load or remove of the magnetic model file, so the
    /// file and the model in use stay together. Never taken while `core`
    /// is held.
    model_files: Mutex<()>,
    subscribers: Mutex<Vec<Sender<EngineEvent>>>,
    /// Test hook: the next run of this tick stage panics.
    tick_panic: Mutex<Option<TickStage>>,
    /// Test hook: called inside a chart install, with `charts` held.
    install_pause: Mutex<Option<InstallPause>>,
    /// Track points and starts on their way to main (see the module docs).
    tracks: Arc<TrackQueue>,
    /// Test hook: runs in `start_track` between the track row and `core`.
    start_track_pause: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Test hook: runs in `clear_mob` after the marks are in main and
    /// before the MOB is deleted, with no lock held.
    clear_pause: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Test hook: runs in `clear_mob` and `delete_route` in place of a wait
    /// on main: the `data` lock is held, `core` must not be.
    main_pause: Mutex<Option<InstallPause>>,
    /// Test hook: `delete_route` returns `Err` after it stopped following,
    /// before main is touched, as a crash would.
    stop_route_delete: AtomicBool,
    /// Test hook: the first chart scan panics (`OpenHooks`).
    first_scan_panics: bool,
    /// Held for a whole GPX import, so two imports never run together.
    /// Never held while `aux` is taken; `core` is taken under it only to
    /// send `DataChanged` (no path takes this lock while holding `core`).
    import_lock: Mutex<()>,
    /// Test hooks for a GPX import (a failure part way, a crash).
    import_hooks: crate::gpx::ImportHooks,
    tides: Arc<crate::tides::Tides>,
    /// The plugin supervisor, if plugins are not switched off. Set once, at
    /// the end of `open`. No alarm, chart or route path reads it.
    plugins: std::sync::OnceLock<Arc<crate::plugins::PluginManager>>,
    /// What plugins may read without `core`: the active route, the variation
    /// setting. Written where `core` changes them, a few instructions each.
    nav_pub: Arc<crate::plugins::services::NavPub>,
}

/// The engine. `Send + Sync`; every method takes `&self`.
pub struct Engine {
    pub(crate) inner: Arc<Inner>,
    stop: Option<Sender<()>>,
    ticker: Option<JoinHandle<()>>,
    /// Closing it tells the track writer to finish and stop.
    writer_stop: Option<Sender<()>>,
    writer: Option<JoinHandle<()>>,
    /// Closing it stops the data-open thread's wait between tries.
    data_stop: Option<Sender<()>>,
    data_thread: Option<JoinHandle<()>>,
    /// The same for the thread that retries a locked safety file.
    safety_stop: Option<Sender<()>>,
    safety_thread: Option<JoinHandle<()>>,
}

/// Lock, recovering from a poisoned mutex: a panic elsewhere must not stop
/// the anchor watch.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    /// How often this thread has taken the `data` lock (test hook: a safety
    /// call must never take it, as that is the way to main's waits).
    static DATA_LOCKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How often this thread has taken the `core` lock (test hook: a bulk
    /// job on main takes it only to send an event, so it never makes the
    /// watches wait).
    static CORE_LOCKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// `lock` for the `data` slot, counting the calls of this thread.
fn lock_data(m: &Mutex<DataSlot>) -> MutexGuard<'_, DataSlot> {
    DATA_LOCKS.with(|c| c.set(c.get() + 1));
    lock(m)
}

/// `lock` for `core`, counting the calls of this thread.
fn lock_core(m: &Mutex<Core>) -> MutexGuard<'_, Core> {
    CORE_LOCKS.with(|c| c.set(c.get() + 1));
    lock(m)
}

fn bundled_state(file_error: Option<String>) -> ModelState {
    let model = WmmModel::bundled();
    ModelState {
        model: Arc::new(model.clone()),
        info: ModelInfo::of(model, ModelSource::Bundled, file_error),
    }
}

/// Read a user's `WMM.COF`. The error names the file. A model older than
/// the bundled one is refused: it would make the variation worse.
fn read_model_file(path: &Path) -> std::result::Result<WmmModel, String> {
    read_model_text(path).map(|(model, _)| model)
}

/// Like `read_model_file`, and also the text that was checked.
fn read_model_text(path: &Path) -> std::result::Result<(WmmModel, String), String> {
    let shown = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{shown}: {e}"))?;
    let model = WmmModel::parse(&text).map_err(|e| format!("{shown}: {e}"))?;
    let bundled = WmmModel::bundled();
    if model.epoch() < bundled.epoch() {
        return Err(format!(
            "{shown}: the model is from {}, older than the built-in {}",
            model.epoch(),
            bundled.epoch()
        ));
    }
    Ok((model, text))
}

/// The model to start with: the user's file if there is one and it is good,
/// else the bundled one (and, for a bad file, why).
fn load_model_on_open(path: &Path) -> ModelState {
    if !path.exists() {
        return bundled_state(None);
    }
    match read_model_file(path) {
        Ok(model) => {
            let info = ModelInfo::of(&model, ModelSource::File, None);
            ModelState {
                model: Arc::new(model),
                info,
            }
        }
        Err(msg) => {
            eprintln!("dhruva: your magnetic model is not used: {msg}");
            bundled_state(Some(msg))
        }
    }
}

pub(crate) fn finite_pos(p: LatLon) -> bool {
    p.lat.is_finite() && p.lon.is_finite()
}

/// Good enough for route following and tracks.
pub(crate) fn usable_for_nav(fix: &PositionFix) -> bool {
    finite_pos(fix.pos)
        && fix
            .accuracy_m
            .is_none_or(|a| a.is_finite() && a <= MAX_NAV_ACCURACY_M)
}

/// A chart scan, errors as text.
struct Scanned {
    catalog: Arc<Catalog>,
    errors: Vec<(PathBuf, String)>,
    /// Every chart folder was read (see `ScanReport::complete`).
    complete: bool,
    /// Folders that could not be read (see `ScanReport::unreadable`).
    unreadable: Vec<PathBuf>,
    /// The scan found what the saved list held (see
    /// `ScanReport::same_as_list`).
    same_as_list: bool,
}

/// Scan `dirs`, ENC cells prepared in `options.prepared_dir` (kept across
/// runs), and add the built-in base map (drawn only while the user has
/// none of their own). If it cannot be set up the failure is listed with
/// the scan's errors and the charts still load.
fn scan(dirs: &[PathBuf], options: &ScanOptions, builtin_dir: &Path) -> Scanned {
    let mut report = Catalog::scan_with_options(dirs, options);
    let mut errors: Vec<(PathBuf, String)> = report
        .errors
        .into_iter()
        .map(|(p, e)| (p, e.to_string()))
        .collect();
    match builtin_basemap::open(builtin_dir) {
        Ok(b) => report.catalog.add_builtin(Arc::new(b)),
        Err(e) => errors.push((builtin_dir.to_path_buf(), e.to_string())),
    }
    Scanned {
        catalog: Arc::new(report.catalog),
        errors,
        complete: report.complete,
        unreadable: report.unreadable,
        same_as_list: report.same_as_list,
    }
}

/// `dirs` plus every library folder not in it.
fn with_library(mut dirs: Vec<PathBuf>, library: &[PathBuf]) -> Vec<PathBuf> {
    for l in library {
        let n = normalise(l);
        if !dirs.iter().any(|d| normalise(d) == n) {
            dirs.push(l.clone());
        }
    }
    dirs
}

/// `dirs` without the library folders (what is saved as `chart_dirs`).
fn without_library(dirs: &[PathBuf], library: &[PathBuf]) -> Vec<PathBuf> {
    let lib: Vec<PathBuf> = library.iter().map(|l| normalise(l)).collect();
    dirs.iter()
        .filter(|d| !lib.contains(&normalise(d)))
        .cloned()
        .collect()
}

/// [`scan`] of `dirs` (library folders included). While the platform
/// limits reading, a saved folder outside every library folder that could
/// not be read or shows no chart is listed as `No access to <folder>`:
/// the app cannot see it, so it is not an empty folder.
fn scan_library(
    dirs: &[PathBuf],
    library: &[PathBuf],
    storage_limited: bool,
    options: &ScanOptions,
    builtin_dir: &Path,
) -> Scanned {
    let mut scanned = scan(dirs, options, builtin_dir);
    if !storage_limited {
        return scanned;
    }
    let lib: Vec<PathBuf> = library.iter().map(|l| normalise(l)).collect();
    for d in without_library(dirs, library) {
        let n = normalise(&d);
        if n.as_os_str().is_empty() || lib.iter().any(|l| n.starts_with(l)) {
            continue;
        }
        let seen = scanned
            .catalog
            .charts()
            .iter()
            .any(|c| c.kind != ChartKind::Basemap && c.path.starts_with(&n));
        let unreadable = scanned.unreadable.iter().any(|u| normalise(u) == n);
        if unreadable || !seen {
            scanned.errors.retain(|(p, _)| normalise(p) != n);
            scanned
                .errors
                .push((d.clone(), format!("{NO_ACCESS_PREFIX}{}", d.display())));
        }
    }
    scanned
}

/// Name the Charts folders that are out (see `Charts::library_out`) as
/// unreadable: never scanned (a card's empty mount point must not look
/// like a folder with no charts), so the scan is incomplete, its prepared
/// cells stay and an automatic group there waits for it.
fn add_library_out(scanned: &mut Scanned, out: &[PathBuf]) {
    for o in out {
        scanned.errors.retain(|(p, _)| p != o);
        scanned.errors.push((
            o.clone(),
            format!(
                "{MISSING_PREFIX}{}. If it is on a memory card, put the card back in.",
                o.display()
            ),
        ));
        if !scanned.unreadable.contains(o) {
            scanned.unreadable.push(o.clone());
        }
        scanned.complete = false;
    }
}

/// One remembered Charts folder (`KEY_LIBRARY_KNOWN`).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
struct KnownLibrary {
    path: PathBuf,
    /// When the platform last gave it, ms since 1970 UTC.
    seen_ms: i64,
}

/// Remember the Charts folders given now and return those given before
/// but not now, unless not given for `LIBRARY_FORGET_MS`. Bounded by
/// `LIBRARY_KNOWN_MAX`. A store that cannot be read or written only costs
/// the naming.
fn remember_library(store: &Store, current: &[PathBuf], now_ms: i64) -> Vec<PathBuf> {
    let known: Vec<KnownLibrary> = match store.get_setting(KEY_LIBRARY_KNOWN) {
        Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_else(|e| {
            eprintln!("dhruva: stored Charts folders are unreadable ({e}): {json}");
            Vec::new()
        }),
        Ok(None) => Vec::new(),
        Err(e) => {
            eprintln!("dhruva: stored Charts folders could not be read: {e}");
            Vec::new()
        }
    };
    let mut next: Vec<KnownLibrary> = Vec::new();
    for p in current {
        if !next.iter().any(|k| normalise(&k.path) == normalise(p)) {
            next.push(KnownLibrary {
                path: p.clone(),
                seen_ms: now_ms,
            });
        }
    }
    let mut out = Vec::new();
    for k in known {
        let given = next
            .iter()
            .any(|n| normalise(&n.path) == normalise(&k.path));
        if given || now_ms.saturating_sub(k.seen_ms) > LIBRARY_FORGET_MS {
            continue;
        }
        if next.len() >= LIBRARY_KNOWN_MAX {
            break;
        }
        out.push(k.path.clone());
        next.push(k);
    }
    match serde_json::to_string(&next) {
        Ok(json) => {
            if let Err(e) = store.set_setting(KEY_LIBRARY_KNOWN, &json) {
                eprintln!("dhruva: could not save the Charts folders: {e}");
            }
        }
        Err(e) => eprintln!("dhruva: could not save the Charts folders: {e}"),
    }
    out
}

/// Delete the prepared cells (`.dpc`) in `options.prepared_dir` that no
/// ENC of `catalog` uses. Only after a complete scan: the cells of a chart
/// folder that could not be read (a card not mounted) may come back.
/// Called with `rescan` held and no other engine lock.
fn prune(catalog: &Catalog, complete: bool, options: &ScanOptions) {
    if !complete {
        return;
    }
    let keep: Vec<PathBuf> = catalog
        .charts()
        .into_iter()
        .filter(|c| c.kind == ChartKind::Enc)
        .map(|c| c.path.clone())
        .collect();
    prune_prepared(&options.prepared_dir, &keep);
}

/// The tile, if it is on the world at a zoom the renderers draw.
pub(crate) fn checked_tile(z: u8, x: u32, y: u32) -> Result<TileId> {
    if z > MAX_ZOOM || u64::from(x) >= 1u64 << z || u64::from(y) >= 1u64 << z {
        return Err(EngineError::InvalidInput(format!(
            "tile {z}/{x}/{y} is off the world"
        )));
    }
    Ok(TileId { z, x, y })
}

/// The tile at zoom `z` holding `at` (kept on the world).
fn tile_holding(at: LatLon, z: u8) -> TileId {
    let (x, y) = lonlat_to_world_px(at, z);
    let last = (1u32 << z) - 1;
    // `as` saturates: west of the world is 0.
    let index = |v: f64| ((v / 256.0).floor() as u32).min(last);
    TileId {
        z,
        x: index(x),
        y: index(y),
    }
}

/// Cells loaded for a tile, each with its chart's path.
type LoadedCells = Vec<(PathBuf, Arc<PreparedCell>)>;

/// One cell of a tile, before the cells are put in order.
struct FoundCell {
    /// Its folder's rank.
    rank: u32,
    /// Above the CM93 cells: an ENC that is not too rough for the zoom.
    upper: bool,
    /// Its own scale, or its CM93 level's.
    scale: u32,
    cell: (PathBuf, Arc<PreparedCell>),
}

/// What [`load_vector_cells`] found for a tile.
struct Loaded {
    cells: LoadedCells,
    /// The folder rank of each cell (parallel to `cells`), so a raster
    /// chart cuts only cells of folders below it.
    ranks: Vec<u32>,
    /// The scale of each cell (parallel to `cells`): an ENC's own, a CM93
    /// cell's its level's.
    scales: Vec<u32>,
    clip_out: Vec<RasterClip>,
    /// ENC cells that could not be loaded, with why (the list is not
    /// cached, and the chart is left out of the quilt).
    failed: Vec<(PathBuf, String)>,
    /// CM93 cells that could not be read: (set root, cell, why). They do
    /// not block caching.
    cm93_bad: Cm93BadCells,
}

/// The cells the quilt draws in `tile` (bottom first): each ENC loaded,
/// and each CM93 set replaced, in its place, by its cells for the tile
/// (coarse to fine), and where raster charts win. In a folder rank, an ENC
/// too rough for the zoom lies among the CM93 cells by scale (over one of
/// its own scale); every other ENC lies above them. A cell that cannot be
/// loaded is left out and listed, with why.
fn load_vector_cells(
    renderer: &TileRenderer,
    tile: TileId,
    only: Option<&HashSet<PathBuf>>,
) -> Loaded {
    let (sources, clip_out) = match only {
        Some(only) => renderer.vector_cells_in_band(tile, only),
        None => renderer.vector_cells_for(tile),
    };
    let mut failed: Vec<(PathBuf, String)> = Vec::new();
    let mut cm93_bad: Cm93BadCells = Vec::new();
    let mut found: Vec<FoundCell> = Vec::new();
    for s in &sources {
        let rank = renderer.folder_rank(&s.info().path);
        if let Some(set) = s.as_cm93() {
            let got = set.cells_for(tile, renderer.detail());
            found.extend(
                got.scales
                    .into_iter()
                    .zip(got.cells)
                    .map(|(scale, cell)| FoundCell {
                        rank,
                        upper: false,
                        scale,
                        cell,
                    }),
            );
            for (cell, why) in got.newly_bad {
                eprintln!("dhruva: CM93 cell skipped: {}: {why}", cell.display());
                cm93_bad.push((set.root().to_path_buf(), cell, why));
            }
            continue;
        }
        let Some(enc) = s.as_vector() else {
            // A chart from the saved list that could not be opened.
            if let Some(why) = s.open_error() {
                failed.push((s.info().path.clone(), why));
            }
            continue;
        };
        let path = s.info().path.clone();
        match enc.prepared() {
            Ok(cell) => {
                let scale = s.info().scale;
                found.push(FoundCell {
                    rank,
                    upper: !too_rough(scale, tile.z),
                    scale,
                    cell: (path, cell),
                });
            }
            Err(e) => {
                eprintln!("dhruva: vector chart skipped: {e}");
                failed.push((path, e.to_string()));
            }
        }
    }
    // Lowest folder first, as the quilt gives them; in a folder the CM93
    // cells and too rough ENCs coarse to fine, then the other ENCs as they
    // came. The sort is stable: an ENC comes after a CM93 cell of its scale.
    found.sort_by_key(|f| {
        let scale = if f.upper { 0 } else { f.scale };
        (Reverse(f.rank), f.upper, Reverse(scale))
    });
    let mut ranks: Vec<u32> = Vec::with_capacity(found.len());
    let mut scales: Vec<u32> = Vec::with_capacity(found.len());
    let mut cells: LoadedCells = Vec::with_capacity(found.len());
    for f in found {
        ranks.push(f.rank);
        scales.push(f.scale);
        cells.push(f.cell);
    }
    Loaded {
        cells,
        ranks,
        scales,
        clip_out,
        failed,
        cm93_bad,
    }
}

fn cell_summary(meta: &CellMeta) -> CellSummary {
    CellSummary {
        name: meta.name.clone(),
        edition: meta.edition,
        update: meta.update,
        issue_date: meta.issue_date.clone(),
        scale: (meta.compilation_scale != 0).then_some(meta.compilation_scale),
        warning: cell_warning(&meta.update_issues).map(str::to_string),
        source_label: (meta.source == CellSource::Cm93).then(|| cm93_source_label(meta)),
    }
}

/// The scale denominator of a CM93 level, by its letter.
fn cm93_level_scale(letter: char) -> u32 {
    match letter {
        'Z' => 20_000_000,
        'A' => 3_000_000,
        'B' => 1_000_000,
        'C' => 200_000,
        'D' => 100_000,
        'E' => 50_000,
        'F' => 20_000,
        _ => 7_500,
    }
}

/// `CM93 (not official), {level} {cell}, {year}` for a CM93 cell named
/// `{level}{index}{subcell}`; the year is left out when the cell has none.
fn cm93_source_label(meta: &CellMeta) -> String {
    let mut chars = meta.name.chars();
    let level = chars.next().unwrap_or('?');
    let cell: String = chars.collect();
    if meta.edition == 0 {
        format!("CM93 (not official), {level} {cell}")
    } else {
        format!("CM93 (not official), {level} {cell}, {}", meta.edition)
    }
}

/// The warning shown with a cell with these update issues: cancelled
/// before out of date; none for ignored files of another edition.
fn cell_warning(issues: &[UpdateIssue]) -> Option<&'static str> {
    let has = |kind| issues.iter().any(|i| i.kind == kind);
    if has(UpdateIssueKind::Cancelled) {
        Some(CANCELLED)
    } else if has(UpdateIssueKind::Stale) {
        Some(OUT_OF_DATE)
    } else {
        None
    }
}

/// Feature `f` as listed to a person. `depth_m`: a sounding's depth;
/// `folder`: the cell's folder, where TXTDSC/NTXTDS files are.
pub(crate) fn chart_object(
    f: &Feature,
    depth_m: Option<f64>,
    folder: Option<&Path>,
) -> ChartObject {
    let mut attrs: BTreeMap<&str, String> = f
        .attrs
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    if let Some(d) = depth_m {
        attrs.insert("VALSOU", d.to_string());
    }
    let text = folder.and_then(|dir| {
        ["TXTDSC", "NTXTDS"]
            .iter()
            .filter_map(|a| f.attrs.get(*a))
            .find_map(|name| read_text_file(dir, name))
    });
    ChartObject {
        class: f.class.clone(),
        class_name: object_class_name(&f.class).unwrap_or(&f.class).to_string(),
        name: f.attrs.get("OBJNAM").cloned(),
        prim: f.prim,
        attributes: attrs
            .iter()
            .map(|(acronym, raw)| ObjectAttribute {
                acronym: acronym.to_string(),
                name: attribute_name(acronym).unwrap_or(acronym).to_string(),
                value: describe_value(acronym, raw),
            })
            .collect(),
        text,
        area: None,
        kind: kind(f, object_class_name(&f.class).unwrap_or(&f.class)),
        light_lines: Vec::new(),
        lighthouse: false,
        depth_min_m: metres(f, "DRVAL1"),
        depth_max_m: metres(f, "DRVAL2"),
        sounding_m: depth_m
            .filter(|d| d.is_finite())
            .or_else(|| metres(f, "VALSOU")),
        notice: is_notice(&f.class),
        depth_unknown: depth_unknown(f),
        water_level: water_level(f),
    }
}

/// The first [`TEXT_MAX_BYTES`] of the file `value` names, read from
/// `folder` only: any path in `value` (with `/` or `\`) is dropped. The
/// file of that exact name, else the one file whose name matches ignoring
/// ASCII case (copies may change the case of names, as for update files).
/// Only a regular file is read, never a FIFO or device. Read lossily as
/// UTF-8; `None` if it cannot be read.
fn read_text_file(folder: &Path, value: &str) -> Option<String> {
    let name = value.rsplit(['/', '\\']).next()?.trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let exact = folder.join(name);
    let path = if exact.is_file() {
        exact
    } else {
        // Regular files only (through links): opening a FIFO would block.
        let mut matches = std::fs::read_dir(folder).ok()?.flatten().filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
                && e.path().is_file()
        });
        let only = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        only.path()
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(TEXT_MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Draw one small-scale tile on a background thread so the base map's
/// indexes are loaded before the user first looks at the chart.
fn warm(renderer: Arc<TileRenderer>) {
    let _ = std::thread::Builder::new()
        .name("dhruva-warm".into())
        .spawn(move || {
            let _ = renderer.render_png(TileId { z: 3, x: 5, y: 3 }, ColourMode::Day);
        });
}

impl Engine {
    /// Open the safety file in `cfg.data_dir` (a missing, damaged or locked
    /// one sounds `StateLost` instead of failing), restore an armed anchor
    /// watch, a MOB and route following, start the tick thread, then open the main
    /// data file on a thread of its own and start scanning the chart folders
    /// in the background (`ChartsChanged` follows when done). A main file
    /// that is missing, damaged or locked does not fail the open: see
    /// [`Engine::data_store_error`].
    pub fn open(cfg: EngineConfig) -> Result<Engine> {
        Engine::open_with_hooks(cfg, OpenHooks::default())
    }

    /// `open` with test hooks.
    #[doc(hidden)]
    pub fn open_with_hooks(cfg: EngineConfig, hooks: OpenHooks) -> Result<Engine> {
        let clock: Clock = cfg.clock.unwrap_or_else(|| Arc::new(Utc::now));
        std::fs::create_dir_all(&cfg.data_dir).map_err(|e| {
            EngineError::Store(format!("cannot create {}: {e}", cfg.data_dir.display()))
        })?;
        let db_path = cfg.data_dir.join(DB_FILE);
        let safety_path = cfg.data_dir.join(SAFETY_FILE);
        let now = clock();
        // A missing, damaged or locked safety file never fails the open and
        // never starts silent: `lost` says why the state is gone.
        let mut safety_bad_kept = false;
        let (mut safety, lost) = match open_safety_file(&safety_path, now, hooks.bad_then_locked) {
            Ok((store, lost)) => (SafetySlot::Open(store), lost),
            Err(SafetyWait::Locked { why, bad_copy }) => {
                eprintln!("dhruva: the safety file is locked, will retry: {why}");
                safety_bad_kept = bad_copy.is_some();
                let detail = match bad_copy {
                    Some(bad) => format!("{SAFETY_UNREADABLE}; a copy is in {}", bad.display()),
                    None => SAFETY_UNREADABLE.to_string(),
                };
                (SafetySlot::Waiting, Some(detail))
            }
            Err(SafetyWait::Fatal(e)) => return Err(e),
        };
        // Whether this open found the safety file new, so that it restored
        // nothing from it. The split may be won by another engine; this one
        // must then still take up what the split copied (`restore_late`). A
        // read error counts as new: `restore_late` is safe to repeat.
        let core_new = match &safety {
            SafetySlot::Open(s) => s.is_new().unwrap_or(true),
            SafetySlot::Waiting => true,
        };
        // A crash test makes the split stop part way, so it runs here, on
        // this thread, and the open fails with it. Otherwise the split runs
        // on the data-open thread, once main is open.
        if let (Some(step), SafetySlot::Open(store)) = (hooks.stop_after, &mut safety) {
            let mut main = Store::open(&db_path)?;
            store.with_open_wait(|s| split(s, Some(&mut main), now, Some(step)))??;
        }

        // A read error on an open store stops the open (it must not start
        // silent); a waiting store reads nothing.
        let read = |key: &str| match &safety {
            SafetySlot::Open(s) => s.get(key),
            SafetySlot::Waiting => Ok(None),
        };
        let boat_gps = match read(KEY_BOAT_GPS)?.as_deref() {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        };

        let mut anchor = AnchorWatch::new();
        let mut anchor_restore_error = None;
        if let Some(json) = read(KEY_ANCHOR)? {
            // On failure the setting is kept (so nothing is lost) and the
            // engine starts disarmed; the error goes to stderr.
            match serde_json::from_str::<AnchorConfig>(&json) {
                Ok(c) => {
                    // With no fix yet, the watch goes GpsLost after 30 s.
                    if let Err(e) = anchor.restore(c, now, !cfg.own_gps_portable) {
                        let msg = format!("stored anchor watch not restored: {e}");
                        eprintln!("dhruva: {msg}");
                        anchor_restore_error = Some(msg);
                    }
                }
                Err(e) => {
                    let msg = format!("stored anchor watch is unreadable ({e}): {json}");
                    eprintln!("dhruva: {msg}");
                    anchor_restore_error = Some(msg);
                }
            }
        }
        if lost.is_some()
            && anchor_restore_error.is_none()
            && matches!(anchor.state(), AnchorState::Disarmed)
        {
            anchor_restore_error = Some(ANCHOR_LOST_TEXT.to_string());
        }

        let sidecar = cfg.data_dir.join(mob_sidecar::SIDECAR_FILE);
        let mut restored = match &safety {
            SafetySlot::Open(store) => restore_mob(store, &sidecar, now)?,
            // Nothing can be read: the MOB alarm sounds, never silence.
            SafetySlot::Waiting => sidecar_lost(
                lost.clone()
                    .unwrap_or_else(|| SAFETY_UNREADABLE.to_string()),
                now,
            ),
        };
        if let Some(detail) = &lost
            && !restored.watch.is_active()
        {
            restored = sidecar_lost(detail.clone(), now);
        }
        let follow = match &mut safety {
            SafetySlot::Open(store) => restore_follow(store, restored.watch.is_active())?,
            SafetySlot::Waiting => FollowRestore {
                follower: None,
                suspended: None,
                note: None,
                last: None,
            },
        };
        let safety_waiting = !safety.is_open();

        // A track that was recording is taken up when main opens, if no
        // other track records by then.
        let tracks = Arc::new(TrackQueue::new());
        // Main is not open yet. Whoever changes the data slot calls
        // `set_available` (a new generation), so the writer follows it.
        tracks.set_available(false);
        // Nothing about the track can stop the open.
        let stored_track = match &safety {
            SafetySlot::Open(s) => read_mob_track(s),
            SafetySlot::Waiting => None,
        };

        // The chart folders and settings are read from main when it opens
        // (see `data_open_loop`); until then these are the defaults.
        // The library folders are made, and what a killed import left is
        // dealt with, before any import can start. Only the cheap part runs
        // here (finishing committed updates, naming the rest); the first
        // scan thread deletes the named folders, so a big half copy never
        // delays the tick loop or a restored anchor alarm. A folder that
        // cannot be made is named by the scan.
        let library_dirs = cfg.library_dirs.clone();
        let mut stale_staging = Vec::new();
        for lib in &library_dirs {
            if let Err(e) = std::fs::create_dir_all(lib) {
                eprintln!("dhruva: cannot make {}: {e}", lib.display());
                continue;
            }
            stale_staging.extend(import::list_stale(lib));
        }
        // Paused downloads (`.download-*`) are never cleaned: each becomes a
        // paused job the user can resume or discard. Their staging folders
        // are in `stale_staging` like any other.
        let downloads = Arc::new(crate::downloads::Downloads::open(
            &library_dirs,
            &mut stale_staging,
            &cfg.data_dir,
            cfg.free_bytes_for_tests.unwrap_or(import::free_bytes),
            cfg.download_http_for_tests,
            &hooks,
        ));
        let dirs = with_library(cfg.chart_dirs.clone(), &library_dirs);
        // Charts come from a background scan started after main's first try.
        let catalog = Arc::new(Catalog::default());
        let detail = 0;
        let hidden: HashSet<PathBuf> = HashSet::new();
        let auto_on = true;
        let group: Option<ChartGroup> = None;
        let s52_restore_error: Option<String> = None;
        let s52 = S52Settings::default();
        let variation_source = VariationSource::Auto;
        let model_path = cfg.data_dir.join(MODEL_FILE);
        let model = load_model_on_open(&model_path);
        let renderer = Arc::new(TileRenderer::new(
            catalog.clone(),
            QuiltSettings {
                detail,
                group: group.clone(),
                hidden: hidden.clone(),
                rank: HashMap::new(),
            },
        ));

        let aux = Aux::new(db_path.clone(), OPENING_MESSAGE);
        // A third one, for plugin reads only: a plugin can never hold the
        // connection a route, chart or MOB path waits for.
        // Plugin reads must end in time (`EngineNav::budgeted`). Opened when
        // first needed and closed while main is unavailable, like `aux`.
        let nav_db = Arc::new(Aux::for_plugins(db_path.clone(), OPENING_MESSAGE));
        let anchor_sent = anchor.state();
        let opened_at = (clock)();
        let nav_pub = Arc::new(crate::plugins::services::NavPub::default());
        nav_pub.set_variation_source(variation_source);
        let inner = Arc::new(Inner {
            drafts: Arc::new(crate::drafts::Drafts::new(clock.clone())),
            clock,
            db_path,
            scan_options: ScanOptions {
                cell_cache_bytes: cfg.prepared_cache_bytes.unwrap_or(PREPARED_CACHE_BYTES),
                list_file: Some(cfg.data_dir.join(CHART_LIST_FILE)),
                ..ScanOptions::new(cfg.data_dir.join(PREPARED_DIR))
            },
            builtin_dir: cfg.data_dir.join(BUILTIN_BASEMAP_DIR),
            core: Mutex::new(Core {
                safety,
                safety_lost: lost.is_some(),
                safety_bad_kept,
                follow_touched: false,
                deleted_routes: Vec::new(),
                mob_track: None,
                mob_track_dirty: false,
                mob_track_next_retry: None,
                mob_track_ended: None,
                track_touched: false,
                anchor_touched: false,
                anchor_allowed: !cfg.own_gps_portable,
                boat_gps,
                anchor,
                anchor_sent,
                last_fix: None,
                motion: MotionSmoother::new(),
                app_visible: true,
                gps_sent: None,
                fix_meter: FixIntervalMeter::new(),
                last_fix_at: None,
                last_recordable_at: None,
                position_old_sent: false,
                missing_since: None,
                missing_sent: false,
                last_device_fix: None,
                clock_seen: opened_at,
                variation_source,
                sim_latched_out: false,
                anchor_restore_sent: anchor_restore_error.clone(),
                anchor_restore_error,
                sim: None,
                follower: follow.follower,
                follow_status: None,
                follow_last: follow.last,
                follow_note: follow.note,
                follow_dirty: false,
                follow_next_retry: None,
                recording: None,
                mob_sent: MobState::Inactive,
                mob_sim_latched_out: false,
                device_since_sim_start: false,
                suspended: follow.suspended,
                mob_var: None,
                mob_track_seq: 0,
                // Restored from the old backup file: not in the safety file yet.
                mob_save_error: restored.from_sidecar.then(|| {
                    "restored from the backup file; not yet saved to the safety file".to_string()
                }),
                mob_next_save_retry: None,
                mob_tick_seq: 0,
                mob_restored: restored.restored,
                mob_state_lost: restored.state_lost,
                mob_restore_sent: restored.error.clone(),
                mob_restore_error: restored.error,
                mob_unreadable_json: restored.junk,
                mob_unreadable_key: restored.copy_key,
                mob_unreadable_copied: restored.copied,
                mob_sidecar: sidecar,
                mob_sidecar_pending: restored.from_sidecar,
                mob_gen: u64::from(restored.restored),
                mob: restored.watch,
            }),
            data: Mutex::new(DataSlot::Unavailable(opening_error())),
            aux,
            nav_db: nav_db.clone(),
            data_state: Mutex::new(DataState {
                error: Some(opening_error()),
                tried: false,
                finished: false,
                notice: None,
            }),
            data_cv: Condvar::new(),
            data_retry_ms: AtomicU64::new(DATA_RETRY.as_millis() as u64),
            safety_retry_ms: AtomicU64::new(SAFETY_RETRY.as_millis() as u64),
            safety_up: Mutex::new(!safety_waiting),
            safety_up_cv: Condvar::new(),
            data_thread_blind: hooks.data_thread_blind_to_safety,
            first_scan_panics: hooks.first_scan_panics,
            before_chart_scan: hooks.before_chart_scan.clone(),
            model: RwLock::new(model),
            model_path,
            places: Mutex::default(),
            charts: Mutex::new(Charts {
                dirs: dirs.clone(),
                renderer,
                catalog,
                errors: Vec::new(),
                generation: 0,
                scanned: false,
                detail,
                group,
                auto_on,
                auto: Vec::new(),
                storage_limited: cfg.storage_limited,
                library: library_dirs.clone(),
                library_out: Vec::new(),
                pending_auto: None,
                notice: None,
                chart_notices: BTreeSet::new(),
                scanned_dirs: Vec::new(),
                off_unsaved: false,
                off_unreadable: false,
                hidden_unreadable: false,
                seen_on: HashSet::new(),
                folder_totals: HashMap::new(),
                scan_errors: Vec::new(),
                hidden,
                first_scan_done: false,
                s52,
                s52_restore_error,
                vectors: DrawListCache::new(DRAW_LIST_CACHE_BYTES),
                failed_cells: HashSet::new(),
                off: HashSet::new(),
                folder_names: HashMap::new(),
                name_hints: NameHints::default(),
                folder_order: Vec::new(),
                bands: vec![Band {
                    charts: HashSet::new(),
                    with_base: true,
                }],
                band_kinds: vec![ChartBand { vector: false }],
                folder_rank: HashMap::new(),
                folders: Vec::new(),
                cm93_bad: HashMap::new(),
            }),
            first_scan: Condvar::new(),
            rescan: Mutex::new(()),
            library: RwLock::new(library_dirs.clone()),
            downloads,
            stale_staging: Mutex::new(stale_staging),
            import: Mutex::new(None),
            import_report: Mutex::new(None),
            import_deletes: Arc::new(ImportDeletes::default()),
            model_files: Mutex::new(()),
            subscribers: Mutex::new(Vec::new()),
            tick_panic: Mutex::new(None),
            install_pause: Mutex::new(None),
            tracks: tracks.clone(),
            start_track_pause: Mutex::new(None),
            clear_pause: Mutex::new(None),
            main_pause: Mutex::new(None),
            stop_route_delete: AtomicBool::new(false),
            import_lock: Mutex::new(()),
            import_hooks: crate::gpx::ImportHooks::default(),
            tides: Arc::new(crate::tides::Tides::new(cfg.data_dir.clone())),
            plugins: std::sync::OnceLock::new(),
            nav_pub,
        });
        // A restored MOB goes on with its track, or starts one: queued for
        // main, before any thread runs.
        {
            let mut core = lock_core(&inner.core);
            // Following or a MOB that came back waits from this start.
            inner.note_missing(&mut core);
            if core.mob.is_active() {
                inner.take_up_mob_track(&mut core, stored_track.clone(), now);
                if core.mob_track == stored_track {
                    core.mob_track_dirty = false;
                }
            } else if let Some(t) = stored_track.filter(|t| t.ended) {
                // With no MOB an unended one is stale and ignored.
                core.mob_track_ended = Some((t.id, t.resume));
            }
        }

        // The track writer, with a connection of its own.
        let (writer_stop, rx) = mpsc::channel::<()>();
        let writer = spawn_writer(tracks, inner.db_path.clone(), rx)
            .map_err(|e| EngineError::Store(format!("cannot start track writer: {e}")))?;

        let (stop, ticker) = if cfg.no_tick_thread {
            (None, None)
        } else {
            let (tx, rx) = mpsc::channel::<()>();
            let weak = Arc::downgrade(&inner);
            let handle = std::thread::Builder::new()
                .name("dhruva-tick".into())
                .spawn(move || tick_loop(weak, rx))
                .map_err(|e| EngineError::Store(format!("cannot start tick thread: {e}")))?;
            (Some(tx), Some(handle))
        };

        // Parse the S-52 library off the caller's thread: the app's first
        // sync bridge call that needs it (the colour table) would otherwise
        // parse chartsymbols.xml on the UI thread. A failed spawn only
        // leaves the parse to that first call.
        let _ = std::thread::Builder::new()
            .name("dhruva-s52-warm".into())
            .spawn(|| {
                Library::builtin();
            });

        if cfg.no_tides {
            inner.tides.disable();
        }
        // Only now, with the watch restored and ticking, open main, on a
        // thread of its own. The chart scan, the tide library and the rest
        // of what needs main start from there.
        let (data_stop, data_rx) = mpsc::channel::<()>();
        let weak = Arc::downgrade(&inner);
        let (main_path, data_safety_path) = (inner.db_path.clone(), cfg.data_dir.join(SAFETY_FILE));
        let before_split = hooks.before_split.clone();
        let data_thread = std::thread::Builder::new()
            .name("dhruva-data-open".into())
            .spawn(move || {
                data_open_loop(
                    weak,
                    data_rx,
                    main_path,
                    data_safety_path,
                    before_split,
                    core_new,
                )
            })
            .map_err(|e| EngineError::Store(format!("cannot start the data-open thread: {e}")))?;
        // The town names for the chart list, read before they are asked for.
        let _ = std::thread::Builder::new()
            .name("dhruva-places".into())
            .spawn(places::warm);
        // A locked safety file is tried again in the background.
        let (safety_stop, safety_rx) = mpsc::channel::<()>();
        let safety_thread = if safety_waiting {
            let weak = Arc::downgrade(&inner);
            let path = safety_path.clone();
            Some(
                std::thread::Builder::new()
                    .name("dhruva-safety-open".into())
                    .spawn(move || safety_open_loop(weak, safety_rx, path))
                    .map_err(|e| {
                        EngineError::Store(format!("cannot start the safety-open thread: {e}"))
                    })?,
            )
        } else {
            None
        };
        // A followed or suspended route restored from the safety file is
        // what plugins read too.
        publish_follow(&inner.nav_pub, &lock_core(&inner.core));
        // A MOB restored from the old backup file goes into the safety file now (or
        // at the tick's retry, if the file is busy). So does a new MOB track.
        {
            let mut core = lock_core(&inner.core);
            if restored.from_sidecar {
                inner.save_mob(&mut core, opened_at);
            } else {
                inner.save_mob_track(&mut core, opened_at);
            }
        }
        // A main file that opens at once is open when `open` returns, so
        // the caller can read marks and settings. A slow or broken one does
        // not hold `open` up: the engine runs without it.
        // A job an earlier engine started is still copying: this engine takes
        // over its progress and its final move.
        let observer = Arc::downgrade(&inner) as Weak<dyn JobObserver>;
        for lib in inner.library_dirs() {
            if let Some(job) = import_job::running_in(&lib) {
                job.attach(observer.clone());
            }
        }
        inner.wait_for_first_try(OPEN_WAIT);
        // Last: nothing above waits for plugins. The plugin threads only
        // listen to the engine's events (like any subscriber) and never
        // take `core`; a failure here leaves the engine running with
        // plugins off.
        if !cfg.plugins_disabled {
            let (tx, events) = mpsc::channel();
            lock(&inner.subscribers).push(tx);
            let weak = Arc::downgrade(&inner);
            let emit: crate::plugins::Emitter = Arc::new(move |ev| {
                if let Some(i) = weak.upgrade() {
                    i.emit(EngineEvent::Plugins(ev));
                }
            });
            let manager = crate::plugins::PluginManager::start(crate::plugins::StartArgs {
                data_dir: cfg.data_dir.clone(),
                wall_now_ms: (inner.clock)().timestamp_millis(),
                launcher: cfg.plugin_launcher,
                hooks: cfg.plugin_hooks,
                events,
                emit,
                nav: Some(Arc::new(EngineNav {
                    db: nav_db,
                    inner: Arc::downgrade(&inner),
                    publ: inner.nav_pub.clone(),
                })),
                nav_pub: inner.nav_pub.clone(),
                drafts: inner.drafts.clone(),
                charts: Some(Arc::new(EngineCharts::new(Arc::downgrade(&inner)))),
                metered: inner.downloads.metered_flag(),
            });
            let _ = inner.plugins.set(manager);
        }
        Ok(Engine {
            inner,
            stop,
            ticker,
            writer_stop: Some(writer_stop),
            writer: Some(writer),
            data_stop: Some(data_stop),
            data_thread: Some(data_thread),
            safety_stop: Some(safety_stop),
            safety_thread,
        })
    }

    // The main data file.

    /// Why the main data file (marks, routes, tracks, settings) cannot be
    /// used, or `None` while it is open. Does not wait for the file. While
    /// the engine is still opening it, the reason says so and
    /// `can_start_new` is false.
    pub fn data_store_error(&self) -> Option<DataStoreError> {
        lock(&self.inner.data_state).error.clone()
    }

    /// `Marks, routes and tracks file was missing; a new one was started.`,
    /// once, if the engine made a new main file in place of a paired one
    /// that had gone.
    pub fn take_data_notice(&self) -> Option<String> {
        lock(&self.inner.data_state).notice.take()
    }

    /// The user's "Start a new data file": only while the main file is
    /// damaged (`can_start_new`), else `InvalidInput`. The old file and its
    /// `-wal` and `-shm` are kept as `.bad-<UTC time>`; a new one is made
    /// and paired with the safety file. Sends `DataStore(None)` and
    /// `DataChanged`. Waits for the track writer to let go of the old file
    /// first. The chart depths were in the old file: the new one is marked,
    /// so `s52_restore_error` stays set until they are saved.
    pub fn start_new_data_file(&self) -> Result<()> {
        let inner = &self.inner;
        let slot = lock_data(&inner.data);
        let old_message = match &*slot {
            DataSlot::Unavailable(e) if e.can_start_new => e.message.clone(),
            _ => {
                return Err(EngineError::InvalidInput(
                    "the data file is not damaged".into(),
                ));
            }
        };
        // Nothing may hold the old file when it is renamed: the second
        // connection is closed (it is, while unavailable) and the writer
        // lets go of its own.
        let g = inner.tracks.set_available(false);
        if !inner.tracks.wait_released(g, WRITER_RELEASE_WAIT) {
            return Err(EngineError::Store(
                "the track writer is busy with the old file; try again".into(),
            ));
        }
        let now = (inner.clock)();
        // The file may have gone since the check (`NotFound`): then there is
        // nothing to keep, and a new one is made all the same.
        match crate::safety_store::keep_bad(&inner.db_path, now) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(EngineError::Store(format!(
                    "cannot keep the old data file: {e}"
                )));
            }
        }
        let mut store = Store::open(&inner.db_path)?;
        let id = {
            let core = lock_core(&inner.core);
            core.safety
                .meta("store_id")
                .and_then(|t| {
                    t.ok_or_else(|| EngineError::Store("safety file has no store id".into()))
                })
                .and_then(|text| {
                    Uuid::parse_str(&text)
                        .map_err(|e| EngineError::Store(format!("bad safety store id: {e}")))
                })
        };
        // A safety file that never saw the split (main was damaged before it
        // ran) is marked, so the next start does not alarm a second time.
        let marked = {
            let mut core = lock_core(&inner.core);
            if matches!(core.safety.meta("migrated"), Ok(None)) {
                match core.safety.mark_lost(now) {
                    Ok(()) => true,
                    Err(e) => {
                        eprintln!("dhruva: could not record the loss of the safety state: {e}");
                        false
                    }
                }
            } else {
                false
            }
        };
        // No one has sounded this loss yet (the data thread could not tell):
        // sound it now, never stay silent.
        if marked {
            inner.safety_lost_late();
        }
        // The new file is unpaired if the id cannot be read (the safety file
        // is locked) or the pairing fails. It is paired at the next open,
        // not in this run.
        match id.and_then(|id| store.finish_safety_split(id)) {
            Ok(()) => {}
            Err(e) => {
                eprintln!("dhruva: the new data file could not be paired (the next open will): {e}")
            }
        }
        mark_s52_lost(&store);
        inner.set_slot(slot, DataSlot::Open(store));
        // The reason main was down is gone: the chart scan's note about it
        // goes, and a followed route is looked for in the new file (it is
        // not there, so it is followed from the saved copy).
        lock(&inner.charts)
            .errors
            .retain(|(p, m)| !(p == &inner.db_path && m == &old_message));
        check_followed_route_exists(inner);
        let _core = lock_core(&inner.core);
        inner.emit(EngineEvent::DataChanged);
        Ok(())
    }

    /// Wait until the main data file is open and the data-open thread has
    /// done its part (the split of the old file and what follows from it).
    /// Test hook. False on timeout, or if main cannot be opened.
    #[doc(hidden)]
    pub fn wait_for_data_open(&self, timeout: std::time::Duration) -> bool {
        let st = lock(&self.inner.data_state);
        let (st, _) = self
            .inner
            .data_cv
            .wait_timeout_while(st, timeout, |s| s.error.is_some() || !s.finished)
            .unwrap_or_else(|e| e.into_inner());
        st.error.is_none() && st.finished
    }

    /// Test hook: the wait between tries at a locked main file.
    #[doc(hidden)]
    pub fn set_data_retry(&self, d: std::time::Duration) {
        self.inner
            .data_retry_ms
            .store(d.as_millis().max(1) as u64, Ordering::Relaxed);
    }

    /// Test hook: the wait between tries at a locked safety file.
    #[doc(hidden)]
    pub fn set_safety_retry(&self, d: std::time::Duration) {
        self.inner
            .safety_retry_ms
            .store(d.as_millis().max(1) as u64, Ordering::Relaxed);
    }

    /// Wait until the safety file is open (it is, unless it was locked at
    /// open). Test hook. False on timeout.
    #[doc(hidden)]
    pub fn wait_for_safety_open(&self, timeout: std::time::Duration) -> bool {
        let up = lock(&self.inner.safety_up);
        let (up, _) = self
            .inner
            .safety_up_cv
            .wait_timeout_while(up, timeout, |up| !*up)
            .unwrap_or_else(|e| e.into_inner());
        *up
    }

    /// Wait until the first chart scan after `open` has finished and its
    /// `ChartsChanged` (if any) has been sent. Test hook. False on timeout.
    #[doc(hidden)]
    pub fn wait_for_first_chart_scan(&self, timeout: std::time::Duration) -> bool {
        let c = lock(&self.inner.charts);
        let (c, _) = self
            .inner
            .first_scan
            .wait_timeout_while(c, timeout, |c| !c.first_scan_done)
            .unwrap_or_else(|e| e.into_inner());
        c.first_scan_done
    }

    /// Run one tick now (simulator fix, anchor timers). Test hook; the tick
    /// thread calls the same code once a second.
    #[doc(hidden)]
    pub fn tick(&self) {
        self.inner.tick();
    }

    pub(crate) fn nav_pub(&self) -> &Arc<crate::plugins::services::NavPub> {
        &self.inner.nav_pub
    }

    pub(crate) fn drafts_queue(&self) -> &Arc<crate::drafts::Drafts> {
        &self.inner.drafts
    }

    pub(crate) fn emit_engine(&self, ev: EngineEvent) {
        self.inner.emit(ev);
    }

    /// The `chart-query` service on this engine's charts. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn chart_query_for_tests(&self) -> Option<Arc<crate::plugins::chart_query::ChartQuery>> {
        self.inner.plugins.get().and_then(|m| m.chart_query())
    }

    pub(crate) fn plugin_manager(&self) -> Option<&Arc<crate::plugins::PluginManager>> {
        self.inner.plugins.get()
    }

    pub fn subscribe(&self) -> Receiver<EngineEvent> {
        let (tx, rx) = mpsc::channel();
        lock(&self.inner.subscribers).push(tx);
        rx
    }

    // Charts.

    /// PNG bytes of one 256 px Web-Mercator tile.
    pub fn render_tile(&self, z: u8, x: u32, y: u32, mode: ColourMode) -> Result<Vec<u8>> {
        self.render_tile_full(z, x, y, mode).map(|d| d.png)
    }

    /// [`Engine::render_tile`], and whether the tile is final. A tile drawn
    /// while a chart failed (not for damaged data) is not complete: the
    /// engine does not cache it, and the app must not keep it either, so
    /// the next draw tries that chart again (#110).
    pub fn render_tile_full(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourMode,
    ) -> Result<Drawn<Vec<u8>>> {
        let (renderer, catalog) = self.inner.renderer_and_catalog();
        let png = renderer
            .render_png_full(TileId { z, x, y }, mode)
            .map(|d| Drawn {
                png: d.png.as_ref().clone(),
                complete: d.complete,
            })
            .map_err(|e| EngineError::Chart(e.to_string()));
        self.inner.note_open_failures(&catalog);
        png
    }

    /// PNG bytes of draw band `band` (see [`Engine::chart_bands`]) for one
    /// tile, on a transparent canvas (the lowest band starts as sea and
    /// holds the base maps); `None` when none of its charts is there. A
    /// band out of range is `InvalidInput`.
    pub fn render_band_tile(
        &self,
        band: u32,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourMode,
    ) -> Result<Option<Vec<u8>>> {
        self.render_band_tile_full(band, z, x, y, mode)
            .map(|d| d.png)
    }

    /// [`Engine::render_band_tile`], and whether the tile is final (see
    /// [`Engine::render_tile_full`]).
    pub fn render_band_tile_full(
        &self,
        band: u32,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourMode,
    ) -> Result<Drawn<Option<Vec<u8>>>> {
        let (renderer, catalog, b) = {
            let c = lock(&self.inner.charts);
            let b = c
                .bands
                .get(band as usize)
                .ok_or_else(|| EngineError::InvalidInput(format!("no chart band {band}")))?
                .clone();
            (c.renderer.clone(), c.catalog.clone(), b)
        };
        let png = renderer
            .render_band_png_full(TileId { z, x, y }, mode, band, &b)
            .map(|d| Drawn {
                png: d.png.map(|png| png.as_ref().clone()),
                complete: d.complete,
            })
            .map_err(|e| EngineError::Chart(e.to_string()));
        self.inner.note_open_failures(&catalog);
        png
    }

    /// The draw bands, top first: each a run of ENC and CM93 charts
    /// (`vector`) or of raster charts. There is always a raster band at the
    /// bottom. Before the user saves an order they are today's three:
    /// overlay packs, ENC and CM93, then the other rasters.
    /// Hidden, switched-off and failed charts and charts outside the active
    /// group are not in any band. Changes with the order and with what is
    /// drawn (`ChartsChanged`).
    pub fn chart_bands(&self) -> Vec<ChartBand> {
        lock(&self.inner.charts).band_kinds.clone()
    }

    /// The order the chart folders draw in, top first: every folder with a
    /// chart, drawable or not.
    pub fn chart_folder_order(&self) -> Vec<PathBuf> {
        lock(&self.inner.charts).effective_folder_order()
    }

    /// The user dragged chart folders: `folders` is the moved list, the
    /// folders the sheet shows in their new order. They take, in that
    /// order, the places the same folders held; the rest stay. A path that
    /// is not a chart folder is `InvalidInput` and nothing changes, nor
    /// does it when the save fails. The order is saved, the chart generation
    /// moves (so tiles are drawn again) and `ChartsChanged` is sent.
    pub fn set_chart_folder_order(&self, folders: &[PathBuf]) -> Result<()> {
        let moved: Vec<PathBuf> = folders.iter().map(|f| normalise(f)).collect();
        // `data` before `charts`, as every setter.
        let mut data = lock_data(&self.inner.data);
        let (saved, effective) = {
            let c = lock(&self.inner.charts);
            let known = c.effective_folder_order();
            if let Some(bad) = moved.iter().find(|f| !known.contains(f)) {
                return Err(EngineError::InvalidInput(format!(
                    "{} is not a chart folder",
                    bad.display()
                )));
            }
            (c.folder_order.clone(), known)
        };
        let new = merge_moved(&saved, &effective, &moved);
        let json = serde_json::to_string(&new).map_err(|e| EngineError::Store(e.to_string()))?;
        data.store()?.set_setting(KEY_FOLDER_ORDER, &json)?;
        {
            let mut c = lock(&self.inner.charts);
            c.folder_order = new;
            c.rebuild();
        }
        drop(data);
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// PNG bytes of the overlay packs (`type=overlay`) for one tile, on a
    /// transparent canvas; `None` when no overlay pack covers it. The app
    /// draws it above the vector charts.
    pub fn render_overlay_tile(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourMode,
    ) -> Result<Option<Vec<u8>>> {
        self.render_overlay_tile_full(z, x, y, mode).map(|d| d.png)
    }

    /// [`Engine::render_overlay_tile`], and whether the tile is final (see
    /// [`Engine::render_tile_full`]).
    pub fn render_overlay_tile_full(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourMode,
    ) -> Result<Drawn<Option<Vec<u8>>>> {
        let (renderer, catalog) = self.inner.renderer_and_catalog();
        let png = renderer
            .render_overlay_png_full(TileId { z, x, y }, mode)
            .map(|d| Drawn {
                png: d.png.map(|png| png.as_ref().clone()),
                complete: d.complete,
            })
            .map_err(|e| EngineError::Chart(e.to_string()));
        self.inner.note_open_failures(&catalog);
        png
    }

    /// Whether any overlay pack is selected (the app then asks for overlay
    /// tiles).
    pub fn overlay_packs_on(&self) -> bool {
        lock(&self.inner.charts).renderer.has_overlay_packs()
    }

    /// The encoded draw list (`dhruva_s52::DrawList`) of one tile, from
    /// the ENC cells the quilt selects for it; `None` when it selects none.
    /// Not tied to a colour mode: colours are indices into
    /// [`Engine::s52_colours`]. `px_per_mm` sizes symbols, text and lines
    /// (a bad value becomes the app's). A cached list is returned as is,
    /// without a copy. A tile off the world is `InvalidInput`.
    ///
    /// A cell that cannot be loaded is skipped and the list is not cached.
    /// The first time, the cell is named in [`Engine::chart_errors`], left
    /// out of the quilt (so raster charts and the base map are no longer
    /// cut under it) and `ChartsChanged` is sent, once per cell.
    pub fn vector_tile(
        &self,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
    ) -> Result<Option<Arc<Vec<u8>>>> {
        self.vector_tile_gen(z, x, y, px_per_mm, None, None)
    }

    /// [`Engine::vector_tile`] for the ENCs of draw band `band` only (see
    /// [`Engine::chart_bands`]); `None` when it holds none there. A band
    /// out of range is `InvalidInput`. Cached by band.
    pub fn vector_band_tile(
        &self,
        band: u32,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
    ) -> Result<Option<Arc<Vec<u8>>>> {
        self.vector_tile_gen(z, x, y, px_per_mm, None, Some(band))
    }

    /// [`Engine::vector_tile`] for a draw that began at chart generation
    /// `started_at` (`None`: now). The list is kept only if the generation
    /// has not moved since, which is what stops a draw that began before
    /// an offset save from entering the cache.
    fn vector_tile_gen(
        &self,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        started_at: Option<u64>,
        band: Option<u32>,
    ) -> Result<Option<Arc<Vec<u8>>>> {
        let tile = checked_tile(z, x, y)?;
        let (renderer, settings, key, only) = {
            let mut c = lock(&self.inner.charts);
            let only = match band {
                Some(b) => Some(
                    c.bands
                        .get(b as usize)
                        .ok_or_else(|| EngineError::InvalidInput(format!("no chart band {b}")))?
                        .charts
                        .clone(),
                ),
                None => None,
            };
            let mut key =
                CacheKey::new(tile, &c.s52, px_per_mm, started_at.unwrap_or(c.generation));
            if let Some(b) = band {
                key = key.with_band(b);
            }
            if let Some(hit) = c.vectors.get(&key) {
                return Ok((!hit.is_empty()).then_some(hit));
            }
            (c.renderer.clone(), c.s52.clone(), key, only)
        };
        // Built with no lock held.
        let Loaded {
            cells,
            mut ranks,
            scales: cell_scales,
            clip_out,
            failed,
            cm93_bad,
        } = load_vector_cells(&renderer, tile, only.as_ref());
        // For the whole map every raster chart may cut.
        if only.is_none() {
            ranks.clear();
        }
        let bytes = if cells.is_empty() {
            Arc::new(Vec::new())
        } else {
            let req = VectorRequest {
                tile,
                settings,
                px_per_mm,
                clip_out,
                cell_scales,
            };
            let refs: Vec<_> = cells.iter().map(|(_, c)| c.as_ref()).collect();
            let list = catch_unwind(AssertUnwindSafe(|| {
                build_draw_list_ranked(&refs, &ranks, &req, Library::builtin()).encode()
            }))
            .map_err(|_| {
                EngineError::Chart(format!("vector tile {z}/{x}/{y} could not be drawn"))
            })?;
            Arc::new(list)
        };
        let newly_failed = {
            let mut c = lock(&self.inner.charts);
            // Kept only if built from the current chart set, and never
            // when it lacks a cell.
            let generation = key.generation;
            if c.generation == generation && failed.is_empty() {
                c.vectors.insert(key, bytes.clone());
            }
            let enc = c.cells_failed(generation, failed);
            c.cm93_cells_bad(cm93_bad) | enc
        };
        if newly_failed {
            self.inner.emit(EngineEvent::ChartsChanged);
        }
        Ok((!bytes.is_empty()).then_some(bytes))
    }

    /// The vector chart objects drawn at `at`, for "what is this?" on a
    /// tap: those within `radius_px` (pixels at map zoom `zoom`) of a point
    /// or line, and the areas holding `at`, from the one cell drawn there,
    /// by the same rules as [`Engine::vector_tile`] at the tile zoom the
    /// map draws at `zoom` (`dhruva_s52::tile_zoom`) and the current S-52
    /// settings. Attributes come decoded; a sounding's depth is its
    /// `VALSOU`. Nothing is found where no vector chart is drawn, nor for a
    /// position or zoom that is not finite.
    ///
    /// A cell that cannot be loaded is handled as in [`Engine::vector_tile`].
    pub fn objects_at(
        &self,
        at: LatLon,
        zoom: f64,
        radius_px: f32,
        px_per_mm: f32,
    ) -> Result<ObjectsAt> {
        let nothing = ObjectsAt {
            cell: None,
            objects: Vec::new(),
            areas: Vec::new(),
            main: None,
            on_object: false,
            depth: None,
        };
        if !(at.lat.is_finite() && at.lon.is_finite() && zoom.is_finite()) {
            return Ok(nothing);
        }
        // 180.05 is -179.95: the tile and the pick use the wrapped point.
        let at = LatLon {
            lat: at.lat,
            lon: norm_lon(at.lon),
        };
        let tile = tile_holding(at, tile_zoom(zoom));
        let (renderer, settings, generation) = {
            let c = lock(&self.inner.charts);
            (c.renderer.clone(), c.s52.clone(), c.generation)
        };
        // Loaded and searched with no lock held.
        let Loaded {
            cells,
            ranks: cell_ranks,
            scales: cell_scales,
            clip_out,
            failed,
            cm93_bad,
        } = load_vector_cells(&renderer, tile, None);
        let found = if cells.is_empty() {
            nothing
        } else {
            let req = PickRequest {
                at,
                zoom,
                radius_px,
                px_per_mm,
                settings,
                clip_out,
                cell_scales,
                cell_ranks,
            };
            let refs: Vec<_> = cells.iter().map(|(_, c)| c.as_ref()).collect();
            let picked = catch_unwind(AssertUnwindSafe(|| pick(&refs, &req, Library::builtin())))
                .map_err(|_| {
                EngineError::Chart(format!(
                    "chart objects at {:.5}, {:.5} could not be read",
                    at.lat, at.lon
                ))
            })?;
            // Every object comes from the same cell.
            match picked.first().and_then(|p| cells.get(p.cell)) {
                None => nothing,
                Some((path, cell)) => {
                    // A CM93 cell has no text files beside it.
                    let folder = (cell.cell.source != CellSource::Cm93)
                        .then(|| path.parent())
                        .flatten();
                    let mut areas: Vec<Cm93AreaInfo> = Vec::new();
                    // Cell area index to index in `areas`.
                    let mut seen: HashMap<u16, usize> = HashMap::new();
                    let mut objects = Vec::new();
                    for p in &picked {
                        let Some(f) = cells
                            .get(p.cell)
                            .and_then(|c| c.1.cell.features.get(p.feature))
                        else {
                            continue;
                        };
                        let mut o = chart_object(f, p.depth_m, folder);
                        if let Geometry::Point(at) = f.geometry
                            && let Some(c) = cells.get(p.cell)
                        {
                            o.light_lines = light_lines(f, c.1.features_in(&same_place(at)));
                            o.lighthouse = at_lighthouse(f, c.1.features_in(&same_place(at)));
                        }
                        if let Some(a) = f.area
                            && let Some(ca) = cell.cell.areas.get(usize::from(a))
                        {
                            o.area = Some(*seen.entry(a).or_insert_with(|| {
                                areas.push(Cm93AreaInfo {
                                    key: ca.key.clone(),
                                    label: ca.label.clone(),
                                    scale: cm93_level_scale(ca.label.chars().next().unwrap_or('?')),
                                    year: cell.meta.edition,
                                    east_m: ca.offset_m.0,
                                    north_m: ca.offset_m.1,
                                    wgs_shift_m: ca.wgs_shift_m,
                                });
                                areas.len() - 1
                            }));
                        }
                        objects.push(o);
                    }
                    let (main, depth) = main_and_depth(&objects);
                    ObjectsAt {
                        cell: Some(cell_summary(&cell.meta)),
                        on_object: on_object(&objects),
                        objects,
                        areas,
                        main,
                        depth,
                    }
                }
            }
        };
        let newly_failed = {
            let mut c = lock(&self.inner.charts);
            let enc = c.cells_failed(generation, failed);
            c.cm93_cells_bad(cm93_bad) | enc
        };
        if newly_failed {
            self.inner.emit(EngineEvent::ChartsChanged);
        }
        Ok(found)
    }

    /// Test hook: the chart generation (see [`Charts::generation`]).
    #[doc(hidden)]
    pub fn chart_generation(&self) -> u64 {
        lock(&self.inner.charts).generation
    }

    /// Test hook: [`Engine::vector_tile`] as a draw that started at chart
    /// generation `generation`.
    #[doc(hidden)]
    pub fn vector_tile_at_generation(
        &self,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        generation: u64,
    ) -> Result<Option<Arc<Vec<u8>>>> {
        self.vector_tile_gen(z, x, y, px_per_mm, Some(generation), None)
    }

    /// Test hook: CM93 cell files read from disk so far, all sets.
    #[doc(hidden)]
    pub fn cm93_loads(&self) -> u64 {
        let catalog = lock(&self.inner.charts).catalog.clone();
        catalog
            .cm93_sets()
            .iter()
            .filter_map(|s| s.as_cm93().map(|c| c.loads()))
            .sum()
    }

    /// Test hook: draw lists held in the vector tile cache.
    #[doc(hidden)]
    pub fn cached_vector_tiles(&self) -> usize {
        lock(&self.inner.charts).vectors.len()
    }

    /// The S-52 colour table of `mode`: index = colour id of a draw list.
    pub fn s52_colours(&self, mode: ColourMode) -> Vec<[u8; 4]> {
        let lib = Library::builtin();
        lib.colour_tokens()
            .iter()
            .map(|t| lib.colour(t, mode))
            .collect()
    }

    /// The S-52 symbol atlas of `mode`, as PNG bytes.
    pub fn s52_atlas(&self, mode: ColourMode) -> Vec<u8> {
        Library::builtin().atlas_png(mode).to_vec()
    }

    /// Every symbol, indexed by id: (id, atlas rect x/y/w/h in pixels,
    /// pivot in pixels from the rect's top-left, drawn width and height in
    /// millimetres). A draw list's symbols are already turned.
    pub fn s52_symbols(&self) -> Vec<S52Symbol> {
        Library::builtin()
            .symbols()
            .iter()
            .map(|d| (d.id, d.atlas_rect, d.pivot, d.size_mm))
            .collect()
    }

    /// Set when the saved S-52 settings could not be had, and the defaults
    /// are used: the stored value is unreadable (it is kept until the user
    /// saves new settings), the data file can't be used (cleared if it
    /// opens later and has them), or a new data file replaced it (kept
    /// across restarts until the depths are saved). Show it to the user:
    /// their safety depth may be shallower than they set.
    pub fn s52_restore_error(&self) -> Option<String> {
        lock(&self.inner.charts).s52_restore_error.clone()
    }

    pub fn s52_settings(&self) -> S52Settings {
        lock(&self.inner.charts).s52.clone()
    }

    /// Save new S-52 display settings. The contour depths must be in order
    /// and within 0 to 1000 m (`S52Settings::validate`: deeper than any
    /// contour a chart has; NaN and infinities fail), else `InvalidInput`
    /// and nothing changes. While the data file can't be used nothing
    /// changes either (`DataUnavailable`). Cached vector tiles are dropped
    /// and `ChartsChanged` sent.
    ///
    /// After a failed restore ([`Engine::s52_restore_error`]), a save that
    /// leaves the depths as they are (a category or text change sends the
    /// depths the engine has, the defaults) does not confirm them: it
    /// applies, but the error stays and the stored value is not replaced,
    /// so a restart still reports it. New depths, or
    /// [`Engine::save_s52_depths`], confirm them.
    pub fn set_s52_settings(&self, s: S52Settings) -> Result<()> {
        self.save_s52(s, false)
    }

    fn save_s52(&self, s: S52Settings, depths_confirmed: bool) -> Result<()> {
        s.validate().map_err(EngineError::InvalidInput)?;
        let json = serde_json::to_string(&s).map_err(|e| EngineError::Store(e.to_string()))?;
        let mut data = lock_data(&self.inner.data);
        // Also for a save that writes nothing: no setting changes while the
        // file is down.
        let store = data.store()?;
        let confirmed = {
            let c = lock(&self.inner.charts);
            let depths = |x: &S52Settings| (x.shallow_m, x.safety_m, x.deep_m);
            c.s52_restore_error.is_none() || depths_confirmed || depths(&s) != depths(&c.s52)
        };
        if confirmed {
            store.set_setting(KEY_S52, &json)?;
        }
        {
            let mut c = lock(&self.inner.charts);
            c.s52 = s;
            if confirmed {
                c.s52_restore_error = None;
            }
            c.drawing_changed();
        }
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// [`Engine::set_s52_settings`] from the user's "Save depths": the
    /// depths count as confirmed even when unchanged, so a restore error
    /// is cleared.
    pub fn save_s52_depths(&self, s: S52Settings) -> Result<()> {
        self.save_s52(s, true)
    }

    /// PNG bytes of one tile: the raster tile with the tile's draw list
    /// painted over it in `mode`, then the overlay tile over that when
    /// there is one. The headless image path; the app paints draw lists
    /// itself.
    pub fn render_tile_with_vectors(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourMode,
        px_per_mm: f32,
    ) -> Result<Vec<u8>> {
        let png = self.render_tile(z, x, y, mode)?;
        let vectors = self.vector_tile(z, x, y, px_per_mm)?;
        let overlay = self.render_overlay_tile(z, x, y, mode)?;
        if vectors.is_none() && overlay.is_none() {
            return Ok(png);
        }
        let chart = |m: String| EngineError::Chart(format!("tile {z}/{x}/{y}: {m}"));
        let mut canvas = tiny_skia::Pixmap::decode_png(&png).map_err(|e| chart(e.to_string()))?;
        if let Some(bytes) = vectors {
            let list = DrawList::decode(&bytes).map_err(chart)?;
            catch_unwind(AssertUnwindSafe(|| {
                dhruva_s52::paint(&list, Library::builtin(), mode, px_per_mm, &mut canvas)
            }))
            .map_err(|_| chart("vector painting failed".into()))?;
        }
        if let Some(bytes) = overlay {
            let over = tiny_skia::Pixmap::decode_png(&bytes).map_err(|e| chart(e.to_string()))?;
            canvas.draw_pixmap(
                0,
                0,
                over.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                tiny_skia::Transform::identity(),
                None,
            );
        }
        canvas.encode_png().map_err(|e| chart(e.to_string()))
    }

    /// The last group notice, cleared by reading it.
    pub fn take_group_notice(&self) -> Option<GroupNotice> {
        lock(&self.inner.charts).notice.take()
    }

    /// What clearing the old chart settings has to say, one at a time,
    /// each once.
    pub fn take_chart_notice(&self) -> Option<ChartNotice> {
        lock(&self.inner.charts).chart_notices.pop_first()
    }

    /// Test hook: while on, every write to the safety file fails.
    #[doc(hidden)]
    pub fn fail_safety_writes(&self, on: bool) {
        lock_core(&self.inner.core).safety.fail_writes(on);
    }

    /// Test hook: how many writes to the safety file were tried. A busy
    /// file makes each one wait, so a tick should add at most one.
    #[doc(hidden)]
    pub fn safety_write_attempts(&self) -> u64 {
        lock_core(&self.inner.core).safety.write_attempts()
    }

    /// Test hook: how many times the calling thread has taken the `data`
    /// lock (one of the two ways to main, with `aux`). The safety calls
    /// (arm, Boat GPS, MOB, fixes, tick) take it never, so main's waits
    /// cannot reach them.
    #[doc(hidden)]
    pub fn data_locks_on_this_thread() -> u64 {
        DATA_LOCKS.with(std::cell::Cell::get)
    }

    /// Test hook: how many times the calling thread has asked for the
    /// second connection to main (`aux`), the other way to main.
    #[doc(hidden)]
    pub fn aux_gets_on_this_thread() -> u64 {
        crate::data_slot::aux_gets_on_this_thread()
    }

    /// Test hook: every way to main the calling thread has taken (`data`
    /// locks and `aux` gets). A call that adds none cannot wait on main.
    #[doc(hidden)]
    pub fn main_ways_on_this_thread() -> u64 {
        Self::data_locks_on_this_thread() + Self::aux_gets_on_this_thread()
    }

    /// Test hook: how many times the calling thread has taken `core`.
    #[doc(hidden)]
    pub fn core_locks_on_this_thread() -> u64 {
        CORE_LOCKS.with(std::cell::Cell::get)
    }

    /// Test hook: some thread holds the `aux` connection now (a list, a
    /// track read or a chunk of a delete is running on it).
    #[doc(hidden)]
    pub fn aux_held(&self) -> bool {
        self.inner.aux.held()
    }

    /// Test hook: some thread holds the `data` lock now (for example one
    /// waiting on a locked main).
    #[doc(hidden)]
    pub fn data_lock_held(&self) -> bool {
        matches!(
            self.inner.data.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }

    /// Test hook: while on, saving or deleting any setting fails.
    #[doc(hidden)]
    pub fn fail_store_writes(&self, on: bool) {
        if let Ok(s) = lock_data(&self.inner.data).store() {
            s.fail_store_writes(on);
        }
    }

    /// The saved chart folders. The library folders are always scanned too
    /// but are not listed here.
    pub fn chart_dirs(&self) -> Vec<PathBuf> {
        without_library(&lock(&self.inner.charts).dirs, &self.inner.library_dirs())
    }

    /// The platform's Charts folders now: an SD card put in or taken out
    /// while the app runs. Returns whether the list changed (compared in
    /// order, as normalised paths); if not, the folders are only noted
    /// as seen now and nothing is scanned. A folder that is not given any
    /// more is named "Cannot find" by the next scan, and one given again
    /// is scanned again. With `rescan` the
    /// charts are scanned again here (`ChartsChanged` follows); otherwise
    /// the caller rescans right after (`set_chart_dirs`) to get the errors.
    pub fn set_library_dirs(&self, dirs: Vec<PathBuf>, rescan: bool) -> bool {
        self.inner.set_library_dirs(dirs, rescan)
    }

    /// Save the chart folders, rescan them and return every file or folder
    /// that failed. A failure to save the setting is returned in the list too
    /// (against the database path).
    pub fn set_chart_dirs(&self, dirs: Vec<PathBuf>) -> Vec<(PathBuf, String)> {
        self.inner.set_chart_dirs(dirs, true, false)
    }

    /// Open every chart in the chart folders again and save a new chart
    /// list, as OpenCPN's forced chart database rebuild does; prepared ENC
    /// cells are made again too. The check at each start trusts a chart
    /// file whose size and time are unchanged; this is for the rare file
    /// changed without either. Returns every file or folder that failed.
    pub fn rebuild_chart_list(&self) -> Vec<(PathBuf, String)> {
        let dirs = lock(&self.inner.charts).dirs.clone();
        self.inner.set_chart_dirs(dirs, false, true)
    }

    // Chart import (see `crate::import` and `crate::import_job`). A plan is
    // opened, started as a job that outlives this engine, driven by workers
    // that ask for the next file and hand its bytes over, and finished.

    /// Plan an import of a picked folder into `<root>/<name>`. `root` must
    /// be a library folder. `source` identifies the picked folder; a folder
    /// from the same source is updated, not copied again. Nothing is
    /// written until `import_start`. Fails with `ImportBusy` while another
    /// plan is open, a job runs in any library folder, or a stopped import is
    /// waiting in any (resume or discard it first). The plan stays open until
    /// `import_start` or `import_abort`.
    pub fn import_plan(
        &self,
        root: &Path,
        name: &str,
        source: &str,
        entries: Vec<SourceEntry>,
    ) -> Result<ImportPlan> {
        self.inner.open_import(root, None, |root| {
            import::plan(root, name, source, entries, import::free_bytes)
        })
    }

    /// Plan an update of the existing folder `<root>/<folder>`: only new
    /// or changed files are copied. Otherwise as `import_plan`.
    pub fn import_update_plan(
        &self,
        root: &Path,
        folder: &str,
        source: &str,
        entries: Vec<SourceEntry>,
    ) -> Result<ImportPlan> {
        self.inner.open_import(root, None, |root| {
            import::plan_update(root, folder, source, entries, import::free_bytes)
        })
    }

    /// Plan an import of single picked files into the folder
    /// `Imported files` of `root`, next to files imported before. Two
    /// picked files with one name are both kept (see `import::plan_files`).
    /// Otherwise as `import_plan`.
    pub fn import_files_plan(&self, root: &Path, entries: Vec<SourceEntry>) -> Result<ImportPlan> {
        self.inner.open_import(root, None, |root| {
            import::plan_files(root, entries, import::free_bytes)
        })
    }

    /// Start the copy of the open plan `id` as a process-wide job and
    /// attach this engine to it: it then sends `ImportProgress` and
    /// `ImportEnded`, and moves the set into place (under the catalog lock,
    /// then rescans) when `import_finish` runs. On an error the plan stays
    /// open.
    pub fn import_start(&self, id: &str) -> Result<()> {
        let mut slot = lock(&self.inner.import);
        if !slot.as_ref().is_some_and(|o| o.plan.id == id) {
            return Err(EngineError::NotFound);
        }
        self.inner.start_open(&mut slot).map(drop)
    }

    /// The next file of job `id` nobody has taken, with its document URI,
    /// or `None` when none is left or the job was stopped or failed.
    pub fn import_next(&self, id: &str) -> Result<Option<(usize, String)>> {
        Ok(self.inner.job(id)?.next())
    }

    /// Copy file `index` of job `id` from `fd` (opened read only by the
    /// caller) into staging. Runs on the caller's thread and holds no engine
    /// lock while it copies. After a failure the job is stopped with the
    /// file named; `import_finish` says so.
    pub fn import_file(&self, id: &str, index: usize, fd: std::fs::File) -> Result<()> {
        // shim until Task 4 (#173): the old callers never start the job.
        let job = self.inner.job_or_start(id)?;
        Ok(job.copy(index, fd)?)
    }

    /// File `index` of job `id` could not be opened: the job stops with it
    /// named. An unknown job does nothing.
    pub fn import_fail(&self, id: &str, index: usize, message: &str) {
        if let Ok(job) = self.inner.job(id) {
            job.fail(index, message);
        }
    }

    /// End job `id`; call once, after every worker has returned. When all is
    /// copied the set is moved into place and the library rescanned
    /// (`ChartsChanged`); a cancelled job deletes its staging folder; any
    /// other end keeps staging for a resume. Always sends `ImportEnded`.
    pub fn import_finish(&self, id: &str) -> Result<JobEnd> {
        Ok(self.inner.job(id)?.finish())
    }

    /// What import `id` gave. Kept for the latest import that was moved into
    /// place only; `None` for any other id.
    pub fn import_report(&self, id: &str) -> Option<ImportReport> {
        let last = lock(&self.inner.import_report);
        last.as_ref()
            .filter(|(of, _)| of == id)
            .map(|(_, report)| report.clone())
    }

    /// Ask job `id` to stop, keeping what is copied. Workers end at their
    /// next chunk; `import_finish` then gives `Stopped(None)`.
    pub fn import_stop(&self, id: &str) -> Result<()> {
        self.inner.job(id)?.stop();
        Ok(())
    }

    /// Ask job `id` to cancel. `import_finish` then deletes its staging
    /// folder. `NotFound` when no job runs under `id`.
    pub fn import_cancel(&self, id: &str) -> Result<()> {
        self.inner.job(id)?.cancel();
        Ok(())
    }

    /// The import now running or waiting to resume, if any: a job in any
    /// library folder first, else the newest stopped import of each.
    pub fn import_state(&self) -> Option<ImportState> {
        let libs = self.inner.library_dirs();
        for lib in &libs {
            if let Some(job) = import_job::running_in(lib) {
                return Some(ImportState::Running {
                    id: job.id().to_owned(),
                    dest: job.plan().dest.clone(),
                    snapshot: job.snapshot(),
                });
            }
        }
        libs.iter()
            .find_map(|lib| import::stopped_import(lib))
            .map(ImportState::Stopped)
    }

    /// Open the plan for the rest of the stopped import `id`, from a new
    /// listing of its source (see `import::resume_plan`). It holds the
    /// plan slot until `import_start` or `import_abort`; aborting it keeps
    /// the stopped import.
    pub fn import_resume_plan(&self, id: &str, entries: Vec<SourceEntry>) -> Result<ImportPlan> {
        let root = self
            .inner
            .library_dirs()
            .into_iter()
            .find(|lib| import::stopped_import(lib).is_some_and(|s| s.id == id))
            .ok_or(EngineError::NotFound)?;
        self.inner.open_import(&root, Some(id), |root| {
            import::resume_plan(root, id, entries, import::free_bytes)
        })
    }

    /// Every file the stopped import `id` was to copy, as its `JOB` keeps
    /// them (rel path, document URI, size, time): a resume of picked
    /// files has no folder to list again.
    pub fn import_stopped_entries(&self, id: &str) -> Result<Vec<SourceEntry>> {
        let stopped = self
            .inner
            .library_dirs()
            .iter()
            .filter_map(|lib| import::stopped_import(lib))
            .find(|s| s.id == id)
            .ok_or(EngineError::NotFound)?;
        import::read_job(&stopped.staging)
            .map(|j| j.entries)
            .ok_or(EngineError::NotFound)
    }

    /// Delete the stopped import `id` with everything it copied. Returns the
    /// bytes freed. It stops being a stopped import at once (the next
    /// import may be planned); its files go on a thread of its own.
    pub fn import_discard(&self, id: &str) -> Result<u64> {
        if import_job::get(id).is_some() || lock(&self.inner.import).is_some() {
            return Err(EngineError::ImportBusy);
        }
        let stopped = self
            .inner
            .library_dirs()
            .iter()
            .filter_map(|lib| import::stopped_import(lib))
            .find(|s| s.id == id)
            .ok_or(EngineError::NotFound)?;
        let bytes = dir_bytes(&stopped.staging);
        // Without `JOB` it is not an import to resume, whatever happens to
        // the delete: the next start deletes what is left.
        std::fs::remove_file(stopped.staging.join(import::JOB_NAME)).map_err(|source| {
            EngineError::Import(import::ImportError::Folder {
                what: import::JOB_NAME.to_owned(),
                source,
            })
        })?;
        self.inner.delete_aborted(stopped.staging);
        Ok(bytes)
    }

    /// Forget the plan `id` that was never started (nothing was written;
    /// a resume plan leaves its stopped import alone). Never fails; an
    /// unknown `id` does nothing. A started import ends with
    /// `import_cancel` and `import_finish`.
    pub fn import_abort(&self, id: &str) {
        let mut slot = lock(&self.inner.import);
        if slot.as_ref().is_some_and(|o| o.plan.id == id) {
            *slot = None;
        }
    }

    /// Test hook: while `on`, deletes of discarded imports wait.
    #[doc(hidden)]
    pub fn hold_import_deletes(&self, on: bool) {
        let d = &self.inner.import_deletes;
        lock(&d.state).0 = on;
        d.cv.notify_all();
    }

    /// Test hook: wait up to `timeout` until no delete of a discarded
    /// import is running. True if none is.
    #[doc(hidden)]
    pub fn wait_for_import_deletes(&self, timeout: std::time::Duration) -> bool {
        let d = &self.inner.import_deletes;
        let (g, _) =
            d.cv.wait_timeout_while(lock(&d.state), timeout, |s| s.1 > 0)
                .unwrap_or_else(|e| e.into_inner());
        g.1 == 0
    }

    /// Test hook: what a chart download's commit sees as "an import is
    /// open" (a plan waiting or a job running).
    #[doc(hidden)]
    pub fn import_open_for_tests(&self) -> bool {
        self.inner.with_library_locked(|open| open)
    }

    /// Every set in a library folder: each direct sub-folder (staging
    /// folders left out) with its size in bytes and where it was imported
    /// from, if it was imported.
    pub fn library_sets(&self) -> Vec<(PathBuf, u64, Option<String>)> {
        let mut sets = Vec::new();
        for lib in &self.inner.library_dirs() {
            let Ok(rd) = std::fs::read_dir(lib) else {
                continue;
            };
            for ent in rd.flatten() {
                let name = ent.file_name();
                let staging = name.to_str().is_none_or(dhruva_core::names::is_work_dir);
                if staging || !ent.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let path = ent.path();
                let bytes = dir_bytes(&path);
                let source = import::read_source(&path);
                sets.push((path, bytes, source));
            }
        }
        sets.sort_by(|a, b| a.0.cmp(&b.0));
        sets
    }

    /// Delete one set: a folder directly inside a library folder (not a
    /// staging folder, not a link). Returns the bytes freed, then rescans.
    /// Refused with `ImportBusy` while a plan is open or an import runs.
    pub fn remove_library_set(&self, path: &Path) -> Result<u64> {
        let bad = |why: &str| EngineError::InvalidInput(format!("{}: {why}", path.display()));
        let parent = path.parent().ok_or_else(|| bad("not a chart set"))?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| bad("not a chart set"))?;
        let in_library = self
            .inner
            .library_dirs()
            .iter()
            .any(|l| normalise(l) == normalise(parent));
        if !in_library || dhruva_core::names::is_work_dir(name) {
            return Err(bad("not a chart set in the Charts folder"));
        }
        // Lock order: `rescan`, then `import`, so a long scan never makes
        // `import_plan` or `import_cancel` wait. `import` is held for the
        // whole removal: no import can start meanwhile.
        let rescan = lock(&self.inner.rescan);
        let slot = lock(&self.inner.import);
        if slot.is_some()
            || self
                .inner
                .library_dirs()
                .iter()
                .any(|l| import_job::running_in(l).is_some())
        {
            return Err(EngineError::ImportBusy);
        }
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => {}
            _ => return Err(bad("not a folder")),
        }
        let bytes = dir_bytes(path);
        std::fs::remove_dir_all(path).map_err(|source| {
            EngineError::Import(import::ImportError::Folder {
                what: path.display().to_string(),
                source,
            })
        })?;
        drop(slot);
        drop(rescan);
        self.inner.rescan_library();
        Ok(bytes)
    }

    pub fn charts(&self) -> Vec<ChartInfo> {
        let catalog = lock(&self.inner.charts).catalog.clone();
        catalog.charts().into_iter().cloned().collect()
    }

    /// Files and folders that failed in the latest chart scan, and vector
    /// charts that could not be loaded since.
    pub fn chart_errors(&self) -> Vec<(PathBuf, String)> {
        lock(&self.inner.charts).errors.clone()
    }

    // Chart groups and quilt settings.

    pub fn list_chart_groups(&self) -> Result<Vec<ChartGroup>> {
        lock_data(&self.inner.data).store()?.list_chart_groups()
    }

    /// Automatic groups, one per chart folder (empty while the switch is
    /// off), but none for the app's own Charts folder while it holds every
    /// chart. They change with each scan.
    ///
    /// Before the first scan ends the list holds the groups of the saved
    /// chart list, or with no list is empty; then, if an automatic group
    /// was restored as active, that one is listed, so the app can name it.
    pub fn list_auto_chart_groups(&self) -> Vec<ChartGroup> {
        let c = lock(&self.inner.charts);
        if c.auto.is_empty()
            && c.auto_on
            && let Some(g) = c.group.as_ref().filter(|g| auto_group_ids::is_auto(&g.id))
        {
            return vec![g.clone()];
        }
        c.auto.clone()
    }

    /// Whether automatic groups are made (default on).
    pub fn auto_chart_groups_on(&self) -> bool {
        lock(&self.inner.charts).auto_on
    }

    /// Switch automatic groups on or off, saved. Turning them off while
    /// one is active makes all charts active.
    pub fn set_auto_chart_groups_on(&self, on: bool) -> Result<()> {
        let mut data = lock_data(&self.inner.data);
        let store = data.store()?;
        let drop_active = !on
            && lock(&self.inner.charts)
                .group
                .as_ref()
                .is_some_and(|g| auto_group_ids::is_auto(&g.id));
        if drop_active {
            // First, so a failure leaves the switch as it was.
            store.delete_setting(KEY_GROUP_ACTIVE)?;
        }
        store.set_setting(KEY_GROUPS_AUTO, if on { "true" } else { "false" })?;
        {
            let mut c = lock(&self.inner.charts);
            c.auto_on = on;
            c.rebuild_auto();
            if drop_active {
                c.group = None;
                c.pending_auto = None;
                c.rebuild();
            }
        }
        if drop_active {
            self.inner.emit(EngineEvent::ChartsChanged);
        }
        Ok(())
    }

    /// Save a hand-made copy of automatic group `id`. Its name is the
    /// automatic one, or "{name} 2", "{name} 3" … when taken (ignoring
    /// case). Unknown or hand-made ids are `InvalidInput`.
    pub fn copy_auto_chart_group(&self, id: &str) -> Result<ChartGroup> {
        let auto = lock(&self.inner.charts)
            .auto
            .iter()
            .find(|g| g.id == id)
            .cloned()
            .ok_or_else(|| {
                EngineError::InvalidInput(format!("no automatic chart group with id {id:?}"))
            })?;
        let taken: Vec<String> = self
            .list_chart_groups()?
            .into_iter()
            .map(|g| g.name.to_lowercase())
            .collect();
        let mut name = auto.name.clone();
        let mut n = 2;
        while taken.contains(&name.trim().to_lowercase()) {
            name = format!("{} {n}", auto.name);
            n += 1;
        }
        let copy = ChartGroup {
            id: Uuid::new_v4().to_string(),
            name,
            elements: auto.elements,
        };
        self.save_chart_group(&copy)?;
        Ok(normalise_group(&copy))
    }

    /// Insert or update a group by id (a new one goes last). Its paths are
    /// stored in the form of chart paths: lexically normalised (no trailing
    /// slash or `.`), file system untouched. A blank name, or one another
    /// group already has (ignoring case), is `InvalidInput`. Saving the
    /// active group changes what is drawn.
    pub fn save_chart_group(&self, g: &ChartGroup) -> Result<()> {
        if auto_group_ids::is_auto(&g.id) {
            return Err(EngineError::InvalidInput(format!(
                "{:?} is an automatic group id",
                g.id
            )));
        }
        let g = normalise_group(g);
        let mut data = lock_data(&self.inner.data);
        data.store()?.save_chart_group(&g)?;
        let changed = {
            let mut c = lock(&self.inner.charts);
            if c.group.as_ref().is_some_and(|a| a.id == g.id) {
                c.group = Some(g);
                c.rebuild();
                true
            } else {
                false
            }
        };
        if changed {
            self.inner.emit(EngineEvent::ChartsChanged);
        }
        Ok(())
    }

    /// Deleting the active group makes all charts active.
    pub fn delete_chart_group(&self, id: &str) -> Result<()> {
        if auto_group_ids::is_auto(id) {
            return Err(EngineError::InvalidInput(format!(
                "{id:?} is an automatic group id"
            )));
        }
        let mut data = lock_data(&self.inner.data);
        let store = data.store()?;
        let was_active = lock(&self.inner.charts)
            .group
            .as_ref()
            .is_some_and(|a| a.id == id);
        if was_active {
            // First, so a failure leaves everything as it was.
            store.delete_setting(KEY_GROUP_ACTIVE)?;
        }
        store.delete_chart_group(id)?;
        if was_active {
            let mut c = lock(&self.inner.charts);
            c.group = None;
            c.rebuild();
            drop(c);
            self.inner.emit(EngineEvent::ChartsChanged);
        }
        Ok(())
    }

    /// Id of the active group; `None` is all charts.
    pub fn active_chart_group(&self) -> Option<String> {
        lock(&self.inner.charts)
            .group
            .as_ref()
            .map(|g| g.id.clone())
    }

    /// `None` makes all charts active; an unknown id is `InvalidInput`.
    pub fn set_active_chart_group(&self, id: Option<&str>) -> Result<()> {
        let mut data = lock_data(&self.inner.data);
        let store = data.store()?;
        let group = match id {
            Some(id) if auto_group_ids::is_auto(id) => {
                let c = lock(&self.inner.charts);
                match c.auto.iter().find(|g| g.id == id).cloned() {
                    Some(g) => Some(g),
                    // Before the first scan: the restored active group is
                    // already chosen, so choosing it again changes nothing.
                    None if c.auto_on
                        && c.auto.is_empty()
                        && c.group.as_ref().is_some_and(|g| g.id == id) =>
                    {
                        return Ok(());
                    }
                    None => {
                        return Err(EngineError::InvalidInput(format!(
                            "no chart group with id {id:?}"
                        )));
                    }
                }
            }
            Some(id) => Some(store.get_chart_group(id)?.ok_or_else(|| {
                EngineError::InvalidInput(format!("no chart group with id {id:?}"))
            })?),
            None => None,
        };
        match id {
            Some(id) => store.set_setting(KEY_GROUP_ACTIVE, id)?,
            None => store.delete_setting(KEY_GROUP_ACTIVE)?,
        }
        {
            let mut c = lock(&self.inner.charts);
            c.group = group;
            c.pending_auto = None;
            c.rebuild();
        }
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// OpenCPN's chart zoom modifier, -5 (less detail) to 5 (more).
    pub fn chart_detail(&self) -> i8 {
        lock(&self.inner.charts).detail
    }

    pub fn set_chart_detail(&self, d: i8) -> Result<()> {
        if !DETAIL_RANGE.contains(&d) {
            return Err(EngineError::InvalidInput(format!(
                "chart detail {d} is outside -5..=5"
            )));
        }
        let mut data = lock_data(&self.inner.data);
        data.store()?.set_setting(KEY_DETAIL, &d.to_string())?;
        {
            let mut c = lock(&self.inner.charts);
            c.detail = d;
            c.rebuild();
        }
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// Charts hidden from the quilt, in path order.
    pub fn hidden_charts(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = lock(&self.inner.charts).hidden.iter().cloned().collect();
        v.sort();
        v
    }

    /// Hide or show one chart. `path` is a chart's `ChartInfo.path`
    /// (normalised lexically before use).
    pub fn set_chart_hidden(&self, path: &Path, hidden: bool) -> Result<()> {
        let path = normalise(path);
        let mut data = lock_data(&self.inner.data);
        let mut set = lock(&self.inner.charts).hidden.clone();
        if hidden {
            set.insert(path);
        } else {
            set.remove(&path);
        }
        let mut list: Vec<&PathBuf> = set.iter().collect();
        list.sort();
        let json = serde_json::to_string(&list).map_err(|e| EngineError::Store(e.to_string()))?;
        data.store()?.set_setting(KEY_HIDDEN, &json)?;
        {
            let mut c = lock(&self.inner.charts);
            c.hidden_unreadable = false;
            c.hidden = set;
            c.rebuild();
        }
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// Whether any chart (other than a base map) of group `id` (all charts
    /// for `None`) that is not hidden in Settings or failed has bounds
    /// containing `at`. Charts switched off count (the group has charts
    /// here; the empty-map message says they are off), and so do packs
    /// drawn on top. An unknown id covers nothing.
    pub fn group_covers(&self, id: Option<&str>, at: LatLon) -> bool {
        let group = match id {
            Some(id) if auto_group_ids::is_auto(id) => {
                match lock(&self.inner.charts).auto.iter().find(|g| g.id == id) {
                    Some(g) => Some(g.clone()),
                    None => return false,
                }
            }
            Some(id) => match lock_data(&self.inner.data)
                .store()
                .and_then(|s| s.get_chart_group(id))
            {
                Ok(Some(g)) => Some(g),
                _ => return false,
            },
            None => None,
        };
        let (catalog, hidden) = {
            let c = lock(&self.inner.charts);
            let gone: HashSet<PathBuf> = c.hidden.union(&c.failed_cells).cloned().collect();
            (c.catalog.clone(), gone)
        };
        catalog.charts().into_iter().any(|i| {
            i.kind != ChartKind::Basemap
                && !hidden.contains(&i.path)
                && group
                    .as_ref()
                    .is_none_or(|g| dhruva_charts::quilt::in_group(&i.path, g))
                && i.bounds.contains(at)
        })
    }

    /// Switch a chart or pack on or off; saved, so it stays so after a
    /// restart (every chart starts on). A store error is returned and
    /// nothing changes. Every chart may be off, also the last one here. An
    /// unknown path (or a base map) is `InvalidInput`.
    pub fn set_chart_on(&self, path: &Path, on: bool) -> Result<()> {
        let path = normalise(path);
        {
            let c = lock(&self.inner.charts);
            let known = c
                .catalog
                .charts()
                .into_iter()
                .any(|i| i.path == path && i.kind != ChartKind::Basemap);
            if !known {
                return Err(EngineError::InvalidInput(format!(
                    "{} is not a chart",
                    path.display()
                )));
            }
        }
        self.save_switch(&[path], on)
    }

    /// Switch every chart in folder `folder` (charts whose file is right
    /// in it) on or off, saved, as [`Engine::set_chart_on`]. A folder with
    /// no chart is `InvalidInput`.
    pub fn set_folder_on(&self, folder: &Path, on: bool) -> Result<()> {
        let folder = normalise(folder);
        let members = lock(&self.inner.charts).charts_in_folder(&folder);
        if members.is_empty() {
            return Err(EngineError::InvalidInput(format!(
                "{} holds no chart",
                folder.display()
            )));
        }
        self.save_switch(&members, on)
    }

    /// The name shown for chart folder `folder`: the one it was given, or
    /// its own.
    pub fn chart_folder_name(&self, folder: &Path) -> String {
        let folder = normalise(folder);
        let c = lock(&self.inner.charts);
        shown_name(&c.folder_names, &c.name_hints, &folder)
    }

    /// Give chart folder `folder` a name, saved: shown in "Charts here", in
    /// the empty-map messages and as its automatic group's name. A blank
    /// name goes back to the folder's own.
    pub fn rename_chart_folder(&self, folder: &Path, name: &str) -> Result<()> {
        let folder = normalise(folder);
        let name = name.trim();
        // `data` before `charts`, as every setter.
        let mut data = lock_data(&self.inner.data);
        let mut names = lock(&self.inner.charts).folder_names.clone();
        let changed = if name.is_empty() {
            names.remove(&folder).is_some()
        } else {
            names.insert(folder, name.to_string()).as_deref() != Some(name)
        };
        if !changed {
            return Ok(());
        }
        self.inner.save_folder_names(&mut data, names)?;
        drop(data);
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// Mark charts `paths` on or off, save the list, then redraw. Nothing
    /// is sent or redrawn when nothing changes, and nothing changes when
    /// the save fails.
    ///
    /// While a group waits for its folder, this choice ends the waiting:
    /// the old settings are cleared in the same save, without the group.
    fn save_switch(&self, paths: &[PathBuf], on: bool) -> Result<()> {
        // `data` before `charts`, as every setter: the saved list and the
        // one in use stay the same.
        let mut data = lock_data(&self.inner.data);
        let mark = |set: &mut HashSet<PathBuf>| {
            let mut changed = false;
            for p in paths {
                changed |= if on {
                    set.remove(p)
                } else {
                    set.insert(p.clone())
                };
            }
            changed
        };
        let (mut set, tidy, keep_hidden) = {
            let c = lock(&self.inner.charts);
            let tidy = c.pending_auto.is_some().then(|| {
                chart_tidy::tidy(
                    &c.catalog.charts(),
                    &c.off,
                    &c.hidden,
                    None,
                    &c.folder_order,
                )
            });
            let set: HashSet<PathBuf> = match &tidy {
                Some(t) => t.off.iter().cloned().collect(),
                None => c.off.clone(),
            };
            (set, tidy, c.hidden_unreadable)
        };
        if !mark(&mut set) && tidy.is_none() {
            return Ok(());
        }
        let mut list: Vec<PathBuf> = set.into_iter().collect();
        list.sort();
        if tidy.is_some() {
            data.store()?.tidy_charts(&list, keep_hidden)?;
        } else {
            let json =
                serde_json::to_string(&list).map_err(|e| EngineError::Store(e.to_string()))?;
            data.store()?.set_setting(KEY_CHARTS_OFF, &json)?;
        }
        {
            // A scan may have switched new files off meanwhile: change the
            // set as it is now.
            let mut c = lock(&self.inner.charts);
            if let Some(t) = tidy {
                c.tidied(t);
            }
            mark(&mut c.off);
            c.off_unreadable = false;
            c.rebuild();
        }
        drop(data);
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// Where to look so that a chart of `folder` is drawn in the middle of
    /// the view after `area` was fitted at zoom `z`: the lowest zoom from
    /// `z` at which one is, at the middle of `area`; if no chart is there,
    /// at the middle of the drawn chart nearest to it. `None` to stay: one
    /// is drawn there already, or none that is on lies in `area`. A chart
    /// reaching far beyond `area` ([`OVERVIEW_TIMES`]) counts only when
    /// there is no other. Base maps do not count.
    pub fn pack_view(
        &self,
        folder: &Path,
        area: dhruva_core::Bounds,
        z: u8,
    ) -> Option<(LatLon, u8)> {
        let folder = normalise(folder);
        let (catalog, quilts) = {
            let c = lock(&self.inner.charts);
            (
                c.catalog.clone(),
                [c.renderer.chart_quilt(), c.renderer.overlay_quilt()],
            )
        };
        // Each chart's first drawing zoom; off and hidden charts are in
        // neither quilt.
        let mut charts: Vec<(u8, dhruva_core::Bounds)> = catalog
            .sources()
            .iter()
            .filter_map(|c| {
                let i = c.info();
                if i.kind == ChartKind::Basemap
                    || !i.path.starts_with(&folder)
                    || !i.bounds.intersects(&area)
                {
                    return None;
                }
                let reach = quilts.iter().find_map(|q| q.first_zoom(&i.path))?;
                let first = (reach.max(c.min_draw_zoom())..=MAX_ZOOM)
                    .find(|&n| !too_far_out(c.as_ref(), n))?;
                Some((first, i.bounds))
            })
            .collect();
        // Degrees squared will do: only the ratio is used.
        let size = |b: &dhruva_core::Bounds| (b.north - b.south) * b.lon_span_deg();
        let near_size = |b: &dhruva_core::Bounds| size(b) <= OVERVIEW_TIMES * size(&area);
        if charts.iter().any(|c| near_size(&c.1)) {
            charts.retain(|c| near_size(&c.1));
        }
        let middle = |b: &dhruva_core::Bounds| LatLon {
            lat: (b.south + b.north) / 2.0,
            lon: norm_lon(b.west + b.lon_span_deg() / 2.0),
        };
        let centre = middle(&area);
        let in_middle = charts
            .iter()
            .filter(|c| c.1.contains(centre))
            .map(|c| c.0)
            .min();
        if let Some(first) = in_middle {
            return (first > z).then_some((centre, first));
        }
        // Never out again from the fitted zoom.
        let zoom = charts.iter().map(|c| c.0).min()?.max(z);
        let near = charts
            .iter()
            .filter(|c| c.0 <= zoom)
            .map(|c| middle(&c.1))
            .min_by(|a, b| distance_nm(centre, *a).total_cmp(&distance_nm(centre, *b)))?;
        Some((near, zoom))
    }

    /// Why the map may show no chart in `view` (at its centre and zoom),
    /// in the active group. Base maps do not count; packs drawn on top do.
    /// [`ViewCoverage::Off`] when charts touch the view and every one is
    /// switched off (failed and Settings-hidden ones aside); else, at the centre,
    /// [`ViewCoverage::Shown`] when a chart that is on draws there,
    /// [`ViewCoverage::ZoomIn`] when charts that are on cover it but none
    /// draws at this zoom (a pack is not drawn far out of its own zoom
    /// levels), and [`ViewCoverage::Nothing`] when no chart covers it. A
    /// switched-off chart at the centre, with another on in the view, gives
    /// [`ViewCoverage::Shown`]: there is nothing to say.
    pub fn view_coverage(&self, view: ViewArea) -> ViewCoverage {
        let at = view.centre;
        let z = view.z.min(MAX_ZOOM);
        let (catalog, quilts, on_here, off_here, off_folders, on_charts, names, chart_folders) = {
            let c = lock(&self.inner.charts);
            let hidden = c.effective_hidden();
            // Older copies of a cell are as if not there.
            let quilt = c.renderer.chart_quilt();
            let mut on_here = false;
            let mut off_here = false;
            let mut on_in_view = false;
            let mut off_folders: Vec<PathBuf> = Vec::new();
            // Every chart that is on in the group: (path, bounds).
            let mut on_charts: Vec<(PathBuf, dhruva_core::Bounds)> = Vec::new();
            for i in c.catalog.charts() {
                if i.kind == ChartKind::Basemap
                    || quilt.replaced_by(&i.path).is_some()
                    || !c
                        .group
                        .as_ref()
                        .is_none_or(|g| dhruva_charts::quilt::in_group(&i.path, g))
                {
                    continue;
                }
                let here = i.bounds.contains(at);
                let in_view = here || i.bounds.intersects(&view.bounds);
                if !hidden.contains(&i.path) {
                    on_charts.push((i.path.clone(), i.bounds));
                    on_here |= here;
                    on_in_view |= in_view;
                } else if in_view
                    && c.off.contains(&i.path)
                    && !c.hidden.contains(&i.path)
                    && !c.failed_cells.contains(&i.path)
                {
                    off_here |= here;
                    off_folders.push(folder_of(&c.folders, &i.path));
                }
            }
            if on_in_view {
                off_folders.clear();
            }
            (
                c.catalog.clone(),
                [c.renderer.chart_quilt(), c.renderer.overlay_quilt()],
                on_here,
                off_here,
                off_folders,
                on_charts,
                (c.folder_names.clone(), c.name_hints.clone()),
                c.folders.clone(),
            )
        };
        let name = |f: &Path| shown_name(&names.0, &names.1, f);
        if !off_folders.is_empty() {
            let mut folders = off_folders;
            folders.sort();
            folders.dedup();
            return ViewCoverage::Off {
                folders: folders
                    .into_iter()
                    .map(|f| {
                        let n = name(&f);
                        (f, n)
                    })
                    .collect(),
            };
        }
        if !on_here {
            return if off_here {
                ViewCoverage::Shown
            } else {
                ViewCoverage::Nothing
            };
        }
        // The charts the renderer would draw in the tile holding the point.
        let drawn_at = |z: u8| -> Vec<PathBuf> {
            let (px, py) = lonlat_to_world_px(at, z);
            let last = (1u64 << z) - 1;
            let cell = |v: f64| ((v / 256.0).floor().max(0.0) as u64).min(last) as u32;
            let tile = TileId {
                z,
                x: cell(px),
                y: cell(py),
            };
            quilts
                .iter()
                .flat_map(|q| catalog.charts_for(tile, q))
                .map(|c| c.info().clone())
                .filter(|i| i.kind != ChartKind::Basemap)
                .filter(|i| i.bounds.contains(at))
                .map(|i| i.path)
                .collect()
        };
        if !drawn_at(z).is_empty() {
            return ViewCoverage::Shown;
        }
        // Not drawn closer in either (only coarser): nothing to advise.
        let Some((zoom, first)) =
            (z + 1..=MAX_ZOOM).find_map(|n| drawn_at(n).into_iter().min().map(|p| (n, p)))
        else {
            return ViewCoverage::Shown;
        };
        let folder = folder_of(&chart_folders, &first);
        let bounds = on_charts
            .iter()
            .filter(|(p, _)| folder_of(&chart_folders, p) == folder)
            .map(|(_, b)| *b)
            .reduce(|a, b| dhruva_core::Bounds {
                south: a.south.min(b.south),
                west: a.west.min(b.west),
                north: a.north.max(b.north),
                east: a.east.max(b.east),
            })
            // `first` is drawn, so it is on: never empty.
            .unwrap_or(dhruva_core::Bounds {
                south: at.lat,
                west: at.lon,
                north: at.lat,
                east: at.lon,
            });
        ViewCoverage::ZoomIn {
            zoom,
            folder_name: name(&folder),
            folder,
            bounds,
        }
    }

    /// Which card, if any, the chart shows at `at`, zoom `z` (see
    /// [`ChartCard`]). Base maps are not charts. A chart covering `at` that
    /// is switched off, hidden or outside the active group is still loaded
    /// there: no card (the group or switched-off message says why). `None`
    /// until the first scan has been installed, so nothing flashes while the
    /// charts are read.
    pub fn chart_card(&self, at: LatLon, z: u8) -> Option<ChartCard> {
        let c = lock(&self.inner.charts);
        if !c.scanned {
            return None;
        }
        let mut charts = c
            .catalog
            .charts()
            .into_iter()
            .filter(|i| i.kind != ChartKind::Basemap)
            .peekable();
        if charts.peek().is_none() {
            return Some(ChartCard::NoCharts);
        }
        let quilt = c.renderer.chart_quilt();
        if z < CHART_EXPECTED_ZOOM
            || charts.any(|i| {
                i.bounds.contains(at)
                    && !c.failed_cells.contains(&i.path)
                    && quilt.replaced_by(&i.path).is_none()
            })
        {
            return None;
        }
        Some(ChartCard::NoChartHere)
    }

    // CM93 offsets.

    /// The outline (lat/lon ring) of CM93 area `area_key` moved by a trial
    /// offset in ground metres, for the live preview. Nothing is saved or
    /// decoded: the outline is kept from the loaded cell. Each value is
    /// clamped to ±10,000 m. `None` for an unknown key, a non-finite value,
    /// or an area whose cell has not been loaded.
    pub fn cm93_area_outline(
        &self,
        area_key: &str,
        east_m: f64,
        north_m: f64,
    ) -> Option<Vec<LatLon>> {
        if !(east_m.is_finite() && north_m.is_finite()) {
            return None;
        }
        let set = self.inner.cm93_set_of_key(area_key)?;
        set.as_cm93()?.area_outline(
            area_key,
            east_m.clamp(-CM93_OFFSET_MAX_M, CM93_OFFSET_MAX_M),
            north_m.clamp(-CM93_OFFSET_MAX_M, CM93_OFFSET_MAX_M),
        )
    }

    /// Save the position offset of CM93 area `area_key`: ground metres east
    /// and north, each clamped to ±10,000. (0, 0) removes it. Not finite,
    /// or a key of no set, is `InvalidInput`. The next draw uses it, and
    /// `ChartsChanged` is sent.
    ///
    /// An offset is a setting. An AI assistant may only propose this call,
    /// as a draft a person approves (design §7); nothing in the engine
    /// calls it on its own.
    pub fn set_cm93_offset(&self, area_key: &str, east_m: f64, north_m: f64) -> Result<()> {
        self.set_cm93_offset_with(area_key, east_m, north_m, &|| {})
    }

    /// Test hook: [`Engine::set_cm93_offset`] running `after_lookup` once
    /// the set has been found and before anything is saved, where a
    /// rescan can be made to land.
    #[doc(hidden)]
    pub fn set_cm93_offset_with(
        &self,
        area_key: &str,
        east_m: f64,
        north_m: f64,
        after_lookup: &dyn Fn(),
    ) -> Result<()> {
        if !(east_m.is_finite() && north_m.is_finite()) {
            return Err(EngineError::InvalidInput(format!(
                "CM93 offset is not a number: {east_m}, {north_m}"
            )));
        }
        let Some(source) = self.inner.cm93_set_of_key(area_key) else {
            return Err(EngineError::InvalidInput(format!(
                "no CM93 set has the area {area_key}"
            )));
        };
        let set = source
            .as_cm93()
            .ok_or_else(|| EngineError::InvalidInput("not a CM93 set".into()))?;
        after_lookup();
        let offset = (
            east_m.clamp(-CM93_OFFSET_MAX_M, CM93_OFFSET_MAX_M),
            north_m.clamp(-CM93_OFFSET_MAX_M, CM93_OFFSET_MAX_M),
        );
        {
            // Saved and applied under one store lock, so two saves do not
            // lose each other's change.
            let mut data = lock_data(&self.inner.data);
            let store = data.store()?;
            let mut offsets = Inner::load_cm93_offsets(store, set.set_id())?;
            if offset == (0.0, 0.0) {
                offsets.remove(area_key);
            } else {
                offsets.insert(area_key.to_string(), offset);
            }
            let key = format!("{KEY_CM93_OFFSETS}{}", set.set_id());
            if offsets.is_empty() {
                store.delete_setting(&key)?;
            } else {
                let json: HashMap<&String, [f64; 2]> =
                    offsets.iter().map(|(k, v)| (k, [v.0, v.1])).collect();
                let json =
                    serde_json::to_string(&json).map_err(|e| EngineError::Store(e.to_string()))?;
                store.set_setting(&key, &json)?;
            }
            // The set first, then the generation: a draw that read the old
            // offsets is then older than the new generation.
            set.set_offsets(offsets);
        }
        lock(&self.inner.charts).drawing_changed();
        // A rescan may have installed a new catalog after the lookup above:
        // its sets read their offsets before this save. Give the current
        // set what is stored now.
        if let Some(now) = self.inner.cm93_set_of_key(area_key)
            && !Arc::ptr_eq(&now, &source)
            && let Some(current) = now.as_cm93()
        {
            let offsets =
                Inner::read_cm93_offsets(&mut lock_data(&self.inner.data), current.set_id());
            current.set_offsets(offsets);
            lock(&self.inner.charts).drawing_changed();
        }
        self.inner.emit(EngineEvent::ChartsChanged);
        Ok(())
    }

    /// Whether any chart or pack in the catalog is switched off. Charts
    /// hidden in Settings or failed to load do not count.
    pub fn any_chart_switched(&self) -> bool {
        let c = lock(&self.inner.charts);
        c.catalog.charts().into_iter().any(|i| {
            c.off.contains(&i.path)
                && !c.hidden.contains(&i.path)
                && !c.failed_cells.contains(&i.path)
        })
    }

    /// The charts switched off (those hidden in Settings and failed ones
    /// aside), in path order. Cheap: for a list of what is hidden.
    pub fn switched_off_charts(&self) -> Vec<PathBuf> {
        let c = lock(&self.inner.charts);
        let mut off: Vec<PathBuf> = c
            .catalog
            .charts()
            .into_iter()
            .map(|i| &i.path)
            .filter(|p| {
                c.off.contains(*p) && !c.hidden.contains(*p) && !c.failed_cells.contains(*p)
            })
            .cloned()
            .collect();
        off.sort();
        off
    }

    /// Every chart of the active group whose box touches `view` (base maps
    /// and failed charts are not listed), top drawn first and hidden ones at
    /// the place they would have; the charts of one folder together, at the
    /// place of its top one.
    pub fn charts_here(&self, view: ViewArea) -> Vec<ChartHere> {
        let StackedHere {
            charts: mut here,
            folders,
            names,
        } = self.stacked_here(view);
        // The folders in the order their first (top) chart comes.
        let mut order: Vec<Option<usize>> = vec![None; folders.len()];
        let mut next = 0;
        for h in &here {
            order[h.folder].get_or_insert_with(|| {
                next += 1;
                next
            });
        }
        // Stable: in a folder the draw order stays.
        here.sort_by_key(|h| order[h.folder]);
        let folder_names: Vec<String> = folders
            .iter()
            .map(|f| shown_name(&names.0, &names.1, f))
            .collect();
        let totals: Vec<u32> = {
            let c = lock(&self.inner.charts);
            folders
                .iter()
                .map(|f| c.folder_totals.get(f).copied().unwrap_or(0))
                .collect()
        };
        let mut places = lock(&self.inner.places);
        here.into_iter()
            .map(|h| {
                let info = h.source.info().clone();
                ChartHere {
                    place: chart_place(&mut places, &info),
                    info,
                    state: h.state,
                    folder: folders[h.folder].clone(),
                    folder_name: folder_names[h.folder].clone(),
                    folder_total: totals[h.folder],
                    on_top: h.overlay,
                }
            })
            .collect()
    }

    /// The place of each chart under `folder` that has one (see
    /// [`ChartHere::place`]), in path order. The first look up of a place
    /// takes a moment: not for the UI thread.
    pub fn chart_places(&self, folder: &Path) -> Vec<(PathBuf, String)> {
        let folder = normalise(folder);
        let catalog = lock(&self.inner.charts).catalog.clone();
        let mut out: Vec<(PathBuf, String)> = catalog
            .charts()
            .into_iter()
            .filter(|i| i.kind != ChartKind::Basemap && i.path.starts_with(&folder))
            // The lock is let go between charts: `charts_here` runs on the
            // UI thread and takes it too.
            .filter_map(|i| {
                let place = chart_place(&mut lock(&self.inner.places), i)?;
                Some((i.path.clone(), place))
            })
            .collect();
        out.sort();
        out
    }

    /// The charts that are drawn and yet seen nowhere in `view`, each with
    /// the folder that covers most of it (which may be its own). Sampled;
    /// empty when it cannot be told cheaply. An older copy of an ENC cell
    /// that is on is always listed, with the newer copy's folder. It may decode tiles: keep it
    /// off the UI thread.
    pub fn charts_under(&self, view: ViewArea) -> HashMap<PathBuf, PathBuf> {
        let StackedHere {
            charts, folders, ..
        } = self.stacked_here(view);
        // Older copies are not drawn: they cover nothing, and lie under
        // the copy used instead.
        let older: HashMap<PathBuf, PathBuf> = charts
            .iter()
            .filter(|h| h.state == ChartHereState::On)
            .filter_map(|h| {
                let (_, folder) = h.replaced_by.as_ref()?;
                Some((h.source.info().path.clone(), folder.clone()))
            })
            .collect();
        let drawn: Vec<&Here> = charts
            .iter()
            .filter(|h| h.state == ChartHereState::On && h.replaced_by.is_none())
            .collect();
        let sources: Vec<Arc<dyn ChartSource>> = drawn.iter().map(|h| h.source.clone()).collect();
        let Some(hidden) =
            dhruva_charts::under::hidden_under(&sources, &sample_points(view), view.z.min(22))
        else {
            return older;
        };
        hidden
            .into_iter()
            .filter_map(|(chart, covers)| {
                let mut count: BTreeMap<&Path, usize> = BTreeMap::new();
                for c in covers {
                    *count.entry(&folders[drawn[c].folder]).or_default() += 1;
                }
                let (folder, _) = count.into_iter().max_by_key(|&(_, n)| n)?;
                Some((sources[chart].info().path.clone(), folder.to_path_buf()))
            })
            .chain(older)
            .collect()
    }

    /// The charts touching `view`, top drawn first.
    fn stacked_here(&self, view: ViewArea) -> StackedHere {
        // Take what is needed under the lock, then work without it.
        let (catalog, quilts, group, hidden, failed, off, names, folders, place) = {
            let c = lock(&self.inner.charts);
            // Only a saved folder order says anything here.
            let place: HashMap<PathBuf, u32> = if c.folder_order.is_empty() {
                HashMap::new()
            } else {
                c.effective_folder_order().into_iter().zip(0u32..).collect()
            };
            (
                c.catalog.clone(),
                [c.renderer.chart_quilt(), c.renderer.overlay_quilt()],
                c.group.clone(),
                c.hidden.clone(),
                c.failed_cells.clone(),
                c.off.clone(),
                (c.folder_names.clone(), c.name_hints.clone()),
                c.folders.clone(),
                place,
            )
        };
        let known: HashSet<&Path> = folders.iter().map(PathBuf::as_path).collect();
        // Each parent directory's folder, so it is worked out once.
        let mut by_parent: HashMap<std::ffi::OsString, usize> = HashMap::new();
        let mut found: Vec<PathBuf> = Vec::new();
        let mut ids: HashMap<PathBuf, usize> = HashMap::new();
        let z = view.z.min(MAX_ZOOM);
        let mut here: Vec<_> = catalog
            .sources()
            .into_iter()
            .filter(|c| {
                let i = c.info();
                i.kind != ChartKind::Basemap
                    && i.bounds.intersects(&view.bounds)
                    && !failed.contains(&i.path)
                    && group
                        .as_ref()
                        .is_none_or(|g| dhruva_charts::quilt::in_group(&i.path, g))
            })
            .map(|source| {
                let p = &source.info().path;
                // An older copy of a cell has the state of the newer one.
                let newer = quilts[0].replaced_by(p);
                let state = if hidden.contains(p) || off.contains(p) {
                    ChartHereState::Off
                } else if newer.map_or_else(
                    || quilts[usize::from(source.is_overlay_pack())].draws(source.as_ref(), z),
                    // An ENC draws from its first zoom in.
                    |n| quilts[0].first_zoom(n).is_some_and(|first| z >= first),
                ) {
                    ChartHereState::On
                } else {
                    ChartHereState::ZoomIn
                };
                let parent = p.parent().unwrap_or(Path::new(""));
                // A CM93 set is a folder itself, and may be a chart folder:
                // its parent says nothing then.
                let own = known.contains(p.as_path());
                let folder = match by_parent.get(parent.as_os_str()) {
                    Some(&id) if !own => id,
                    _ => {
                        let f = holding_folder(&known, p);
                        let id = *ids.entry(f.to_path_buf()).or_insert_with(|| {
                            found.push(f.to_path_buf());
                            found.len() - 1
                        });
                        if !own {
                            by_parent.insert(parent.as_os_str().to_owned(), id);
                        }
                        id
                    }
                };
                let overlay = source.is_overlay_pack();
                let replaced_by =
                    newer.map(|n| (n.to_path_buf(), holding_folder(&known, n).to_path_buf()));
                let key = (
                    Reverse(place.get(&found[folder]).copied().unwrap_or(u32::MAX)),
                    stack_key(source.info(), overlay, z),
                );
                let h = Here {
                    source,
                    state,
                    folder,
                    overlay,
                    replaced_by,
                };
                (key, h)
            })
            .collect();
        // Greatest first; the path settles what is left.
        here.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.source.info().path.cmp(&a.1.source.info().path))
        });
        // Each older copy goes directly beneath the copy used instead, if
        // that one is in view.
        let in_view: HashSet<PathBuf> = here
            .iter()
            .map(|(_, h)| h.source.info().path.clone())
            .collect();
        let mut beneath: HashMap<PathBuf, Vec<Here>> = HashMap::new();
        let mut charts = Vec::with_capacity(here.len());
        for (_, h) in here {
            match &h.replaced_by {
                Some((n, _)) if in_view.contains(n) => {
                    beneath.entry(n.clone()).or_default().push(h)
                }
                _ => charts.push(h),
            }
        }
        if !beneath.is_empty() {
            charts = charts
                .into_iter()
                .flat_map(|h| {
                    let older = beneath.remove(&h.source.info().path);
                    std::iter::once(h).chain(older.into_iter().flatten())
                })
                .collect();
        }
        StackedHere {
            charts,
            folders: found,
            names,
        }
    }

    /// How many areas of the CM93 set at `set_root` have an offset. 0 for
    /// a folder that is not a set.
    pub fn cm93_adjusted_areas(&self, set_root: &Path) -> u32 {
        let catalog = lock(&self.inner.charts).catalog.clone();
        let canon = std::fs::canonicalize(set_root).ok();
        let Some(source) = catalog.cm93_sets().into_iter().find(|s| {
            s.as_cm93().is_some_and(|c| {
                c.root() == set_root
                    || canon
                        .as_deref()
                        .is_some_and(|p| p.to_str() == Some(c.set_id()))
            })
        }) else {
            return 0;
        };
        let Some(set) = source.as_cm93() else {
            return 0;
        };
        // The offsets the set holds are the stored ones (given at install
        // and at every save), so main is not read: the chart list asks for
        // this on the UI thread.
        u32::try_from(set.offset_count()).unwrap_or(u32::MAX)
    }

    // Position.

    /// A fix from the device GPS. Always reaches the anchor watch (when
    /// Boat GPS); see the module docs for the rest while simulating.
    pub fn push_fix(&self, fix: PositionFix) {
        let now = (self.inner.clock)();
        let var = self.inner.variation_for_fix(&fix, now);
        let mut core = lock_core(&self.inner.core);
        self.inner.handle_fix(&mut core, fix, now, var);
    }

    /// Start (`Some`) or stop (`None`) the simulator. Not saved: it is off
    /// after a restart. Stopping it clears a simulated `last_fix`.
    ///
    /// Only going from off to on is a start, which lets simulator fixes into
    /// the anchor watch again until the next device fix. Sending a config
    /// (the same or a changed one) while it already runs restarts the run
    /// from the new config but is not a start: the latch stays.
    pub fn set_simulator(&self, cfg: Option<SimConfig>) {
        let now = (self.inner.clock)();
        let mut core = lock_core(&self.inner.core);
        let was_off = core.sim.is_none();
        core.sim = cfg.map(|c| Simulator::new(c, now));
        if was_off != core.sim.is_none() {
            core.motion.reset();
        }
        if was_off && core.sim.is_some() {
            core.sim_latched_out = false;
            core.device_since_sim_start = false;
        }
        if core.sim.is_none()
            && core
                .last_fix
                .as_ref()
                .is_some_and(|f| f.source == FixSource::Simulator)
        {
            core.last_fix = None;
            core.last_fix_at = None;
            core.last_recordable_at = None;
            core.position_old_sent = false;
            // On a route, the wait for a position starts at this drop.
            self.inner.note_missing(&mut core);
            // So the screen reads `last_fix` again and drops the boat.
            self.inner.emit(EngineEvent::PositionOld);
        }
    }

    /// The app is on screen (`true`) or not. Off screen the GPS is read
    /// less often unless a MOB or the anchor watch needs it.
    pub fn set_app_visible(&self, visible: bool) {
        let mut core = lock_core(&self.inner.core);
        core.app_visible = visible;
        self.inner.send_gps_request(&mut core);
    }

    /// What the GPS source should do now.
    pub fn gps_request(&self) -> GpsRequest {
        let core = lock_core(&self.inner.core);
        self.inner.gps_request_of(&core)
    }

    /// The median time between device fixes, in seconds (`None` until two
    /// gaps are known). Simulator fixes do not count.
    pub fn fix_interval_s(&self) -> Option<f64> {
        lock_core(&self.inner.core).fix_meter.median_s()
    }

    pub fn last_fix(&self) -> Option<PositionFix> {
        lock_core(&self.inner.core).last_fix.clone()
    }

    /// Whether [`Engine::last_fix`] is too old to be where the boat is now
    /// (see [`EngineEvent::PositionOld`]). False when there is no fix.
    pub fn position_is_old(&self) -> bool {
        let mut core = lock_core(&self.inner.core);
        // Read under the lock, so it is never behind `clock_seen`.
        let now = (self.inner.clock)();
        core.position_is_old(now)
    }

    /// There is no [`Engine::last_fix`] at all, a route is followed or a MOB
    /// is on, and it has been so for as long as makes a position old,
    /// counted from this start or from when following or the MOB began.
    pub fn position_missing(&self) -> bool {
        let mut core = lock_core(&self.inner.core);
        // Read under the lock, so it is never behind `clock_seen`.
        let now = (self.inner.clock)();
        core.position_is_missing(now)
    }

    /// Which colours to show now (see `colours.rs`). Keeps no state.
    pub fn colours(&self, ask: &ColoursAsk) -> ColoursNow {
        let (sight, now) = {
            let mut core = lock_core(&self.inner.core);
            // Read under the lock, so it is never behind `clock_seen`.
            let now = (self.inner.clock)();
            let old = core.position_is_old(now);
            let sight = Sight {
                last_fix: core.last_fix.clone(),
                old,
                device: core.last_device_fix.clone(),
            };
            (sight, now)
        };
        colours::decide(ask, &sight, now)
    }

    /// The smoothed speed and course shown with the last displayed fix.
    pub fn last_motion(&self) -> Motion {
        lock_core(&self.inner.core).motion.current()
    }

    // Magnetic variation.

    /// The variation at `at`, now. Uses the GPS date of the latest device
    /// fix when the clock is more than 30 days away from it.
    pub fn variation_at(&self, at: LatLon) -> Variation {
        let now = (self.inner.clock)();
        self.inner.variation_at(at, now, None)
    }

    /// The magnetic model in use.
    pub fn magnetic_model(&self) -> ModelInfo {
        self.inner
            .model
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .info
            .clone()
    }

    /// Use a `WMM.COF` file the user picked, and keep a copy in the data
    /// folder. A file that does not parse, or is older than the bundled
    /// model, is refused (`BadFile`) and nothing changes.
    pub fn load_magnetic_model(&self, src: &Path) -> Result<ModelInfo> {
        let _files = lock(&self.inner.model_files);
        let (model, text) = read_model_text(src).map_err(EngineError::BadFile)?;
        // Write the text that was checked to a temporary name first so a
        // failed write leaves the old file alone.
        let tmp = self.inner.model_path.with_extension("COF.tmp");
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, &self.inner.model_path))
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                EngineError::Store(format!(
                    "cannot save {}: {e}",
                    self.inner.model_path.display()
                ))
            })?;
        let info = ModelInfo::of(&model, ModelSource::File, None);
        let mut st = self.inner.model.write().unwrap_or_else(|e| e.into_inner());
        *st = ModelState {
            model: Arc::new(model),
            info: info.clone(),
        };
        Ok(info)
    }

    /// Go back to the bundled model and delete the user's file.
    pub fn remove_magnetic_model(&self) -> Result<ModelInfo> {
        let _files = lock(&self.inner.model_files);
        match std::fs::remove_file(&self.inner.model_path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(EngineError::Store(format!(
                    "cannot delete {}: {e}",
                    self.inner.model_path.display()
                )));
            }
        }
        let st = bundled_state(None);
        let info = st.info.clone();
        *self.inner.model.write().unwrap_or_else(|e| e.into_inner()) = st;
        Ok(info)
    }

    pub fn variation_source(&self) -> VariationSource {
        lock_core(&self.inner.core).variation_source
    }

    /// `InvalidInput` unless a manual value is finite and within 180 degrees.
    pub fn set_variation_source(&self, s: VariationSource) -> Result<()> {
        if !s.is_valid() {
            return Err(EngineError::InvalidInput(
                "variation must be a number from -180 to 180".to_string(),
            ));
        }
        let json = serde_json::to_string(&s).map_err(|e| EngineError::Store(e.to_string()))?;
        // `data` across both, so two setters cannot interleave.
        let mut data = lock_data(&self.inner.data);
        data.store()?.set_setting(KEY_VARIATION, &json)?;
        lock_core(&self.inner.core).variation_source = s;
        self.inner.nav_pub.set_variation_source(s);
        Ok(())
    }

    // Boat GPS.

    /// Whether this device's GPS is the boat's GPS; `None` until the user
    /// has answered.
    /// `Some(false)` on a device that never runs the anchor watch, whatever
    /// was saved.
    pub fn boat_gps(&self) -> Option<bool> {
        let core = lock_core(&self.inner.core);
        if core.anchor_allowed {
            core.boat_gps
        } else {
            Some(false)
        }
    }

    /// Whether this device may run the anchor watch: false when its own GPS
    /// is carried (`EngineConfig::own_gps_portable`). The anchor watch then
    /// runs on a fixed, always-on device aboard.
    pub fn anchor_allowed(&self) -> bool {
        lock_core(&self.inner.core).anchor_allowed
    }

    /// Setting this to `false` while the anchor watch is armed does not
    /// disarm it: fixes stop reaching it and it raises GpsLost after 30 s.
    /// `true` is refused (`NotBoatGps`) on a device that never runs the
    /// anchor watch.
    pub fn set_boat_gps(&self, v: bool) -> Result<()> {
        let mut core = lock_core(&self.inner.core);
        if v && !core.anchor_allowed {
            return Err(EngineError::NotBoatGps);
        }
        core.safety
            .set(KEY_BOAT_GPS, if v { "true" } else { "false" })?;
        core.boat_gps = Some(v);
        Ok(())
    }

    // Anchor watch.

    /// Arm at `at`, or at the latest fix when `None`. Checks, in order:
    /// Boat GPS (`NotBoatGps`), a fix that is not old (`NoFix`; an old one is
    /// where the boat was), the radius and position
    /// (`InvalidInput`). The config is saved before the watch is armed; if
    /// saving fails, the watch is left as it was and the error returned.
    pub fn arm_anchor(&self, at: Option<LatLon>, radius_m: f64) -> Result<()> {
        let now = (self.inner.clock)();
        let mut core = lock_core(&self.inner.core);
        if !core.anchor_allowed || core.boat_gps != Some(true) {
            return Err(EngineError::NotBoatGps);
        }
        let anchor = match at {
            Some(p) => p,
            None if core.position_is_old(now) => return Err(EngineError::NoFix),
            None => core.last_fix.as_ref().ok_or(EngineError::NoFix)?.pos,
        };
        let cfg = AnchorConfig { anchor, radius_m };
        let mut watch = AnchorWatch::new();
        watch.arm(cfg, now)?;
        let json = serde_json::to_string(&cfg).map_err(|e| EngineError::Store(e.to_string()))?;
        core.safety.set(KEY_ANCHOR, &json)?;
        core.anchor = watch;
        core.anchor_touched = true;
        core.anchor_restore_error = None;
        core.sim_latched_out = false;
        self.inner.send_anchor(&mut core, true);
        Ok(())
    }

    /// Disarm and forget the saved config. If the setting cannot be deleted
    /// the watch stays armed (so a restart cannot bring back a watch the user
    /// thinks is off) and the error is returned.
    pub fn disarm_anchor(&self) -> Result<()> {
        let mut core = lock_core(&self.inner.core);
        core.safety.delete(KEY_ANCHOR)?;
        core.anchor.disarm();
        core.anchor_touched = true;
        core.anchor_restore_error = None;
        self.inner.send_anchor(&mut core, true);
        Ok(())
    }

    pub fn anchor_state(&self) -> AnchorState {
        lock_core(&self.inner.core).anchor.state()
    }

    /// Set when the anchor watch saved before the last shutdown could not be
    /// restored on open (the engine then started disarmed and the setting
    /// was kept). Cleared by `arm_anchor` and `disarm_anchor`.
    pub fn anchor_restore_error(&self) -> Option<String> {
        lock_core(&self.inner.core).anchor_restore_error.clone()
    }

    pub fn anchor_config(&self) -> Option<AnchorConfig> {
        lock_core(&self.inner.core).anchor.config()
    }

    // Waypoints and routes.

    pub fn save_waypoint(&self, w: &Waypoint) -> Result<()> {
        lock_data(&self.inner.data).store()?.save_waypoint(w)
    }

    /// Reads on the second connection: `core` is not held, so a list of
    /// 100k marks never delays the tick or a MOB press.
    pub fn list_waypoints(&self) -> Result<Vec<Waypoint>> {
        self.inner.aux.get()?.list_waypoints()
    }

    /// Marks in a box, nearest its centre first, and how many it holds.
    /// Reads on the second connection.
    pub fn marks_in_box(
        &self,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        limit: usize,
    ) -> Result<(Vec<Waypoint>, usize)> {
        self.inner
            .aux
            .get()?
            .marks_in_box(south, west, north, east, limit)
    }

    /// What the chart draws for the marks in `view`: every mark up to 300,
    /// clusters above. Reads on the second connection, never `core`.
    pub fn marks_in_view(
        &self,
        view: &crate::model::MarkView,
    ) -> Result<crate::model::MarksInView> {
        self.inner.aux.get()?.marks_in_view(view)
    }

    /// One page of marks in `order`, with a name search. Reads on the second
    /// connection.
    pub fn list_marks_page(
        &self,
        offset: usize,
        limit: usize,
        query: Option<&str>,
        order: crate::model::MarkOrder,
    ) -> Result<(Vec<Waypoint>, usize)> {
        self.inner
            .aux
            .get()?
            .list_marks_page(offset, limit, query, order)
    }

    /// One page of route summaries. Reads on the second connection.
    pub fn list_routes_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<RouteSummary>, usize)> {
        self.inner.aux.get()?.list_routes_page(offset, limit)
    }

    pub fn delete_waypoint(&self, id: Uuid) -> Result<()> {
        lock_data(&self.inner.data).store()?.delete_waypoint(id)
    }

    /// Save a route. The followed route is not changed (the app activates
    /// it again), but the route a MOB suspended takes the new points: it
    /// cannot be activated during the MOB, and its resume must follow
    /// what the chart shows (issue #141).
    pub fn save_route(&self, r: &Route) -> Result<()> {
        lock_data(&self.inner.data).store()?.save_route(r)?;
        // `data` is let go before `core` is taken.
        refresh_suspended_route(&self.inner, r);
        Ok(())
    }

    /// Give a route a new name, trimmed; a blank one is refused. A followed
    /// or MOB-suspended copy takes the name and keeps its points and its
    /// place. `data` is never held with `core`.
    pub fn rename_route(&self, id: Uuid, name: &str) -> Result<()> {
        let name = new_name(name)?;
        lock_data(&self.inner.data)
            .store()?
            .rename_route(id, name)?;
        rename_route_copies(&self.inner, id, name);
        Ok(())
    }

    /// A name for a new route from `from` to `to`: after the marks within
    /// 0.25 nm of its ends, else `fallback`, with a number if it is taken.
    /// Reads on the second connection.
    pub fn suggest_route_name(&self, from: LatLon, to: LatLon, fallback: &str) -> Result<String> {
        self.inner.aux.get()?.suggest_route_name(from, to, fallback)
    }

    /// Reads on the second connection: `core` is not held.
    pub fn get_route(&self, id: Uuid) -> Result<Route> {
        self.inner.aux.get()?.get_route(id)
    }

    /// Reads on the second connection: `core` is not held.
    pub fn list_routes(&self) -> Result<Vec<RouteSummary>> {
        self.inner.aux.get()?.list_routes()
    }

    /// Delete a route. Deleting the one being followed stops following it
    /// first: under `core` the saved `follow` goes and the follower stops,
    /// then `core` is let go and main deletes the route. A crash between
    /// the two leaves the route and no follow, never a follow of a missing
    /// route. `data` is never held with `core`.
    pub fn delete_route(&self, id: Uuid) -> Result<()> {
        // A main file known to be unavailable: refuse before anything stops.
        // (A busy file keeps the order above.)
        lock_data(&self.inner.data).store()?;
        self.stop_following_route(id)?;
        if self.inner.stop_route_delete.load(Ordering::SeqCst) {
            return Err(EngineError::Store("route delete stopped for a test".into()));
        }
        {
            let mut data = lock_data(&self.inner.data);
            self.inner.pause_in_main();
            data.store()?.delete_route(id)?;
        }
        // A route activated while main was busy: stop it again. The route is
        // gone already, so a failure here is only logged.
        if let Err(e) = self.stop_following_route(id) {
            eprintln!("dhruva: could not stop following the deleted route: {e}");
        }
        Ok(())
    }

    /// Delete the route only if the data file holds it exactly as `saved`
    /// and it is neither followed nor suspended by the MOB. Unlike
    /// [`Engine::delete_route`] this never stops following.
    pub(crate) fn delete_route_as_saved(&self, saved: &Route) -> Result<()> {
        let in_use = || {
            let core = lock_core(&self.inner.core);
            [&core.follower, &core.suspended]
                .into_iter()
                .flatten()
                .any(|f| f.route_id() == saved.id)
        };
        let followed = || EngineError::InvalidInput("This route is being followed.".into());
        if in_use() {
            return Err(followed());
        }
        {
            // `data` is held across the look and the delete, so no save
            // comes between them, and let go before `core` is taken.
            let mut data = lock_data(&self.inner.data);
            let store = data.store()?;
            match store.get_route(saved.id) {
                Ok(now) if now == *saved => store.delete_route(saved.id)?,
                Ok(_) | Err(EngineError::NotFound) => {
                    return Err(EngineError::InvalidInput("This route was changed.".into()));
                }
                Err(e) => return Err(e),
            }
        }
        // Following began while the file was busy: the route goes back.
        if in_use() {
            self.save_route(saved)?;
            return Err(followed());
        }
        Ok(())
    }

    /// Under `core`: if route `id` is followed (or suspended by the MOB),
    /// delete its saved follow state and drop it. If the safety file cannot
    /// be written nothing changes and the delete fails.
    fn stop_following_route(&self, id: Uuid) -> Result<()> {
        let mut core = lock_core(&self.inner.core);
        // While the safety file is locked the stored `follow` is unseen: a
        // stored copy of a route deleted now is dropped when the file opens.
        if !core.safety.is_open() && !core.deleted_routes.contains(&id) {
            core.deleted_routes.push(id);
        }
        let following = core.follower.as_ref().is_some_and(|f| f.route_id() == id);
        // A route the MOB suspended is no longer there to resume.
        let suspended = core.suspended.as_ref().is_some_and(|f| f.route_id() == id);
        let mut gone: Vec<&str> = Vec::new();
        if following {
            gone.push(KEY_FOLLOW);
        }
        if suspended {
            gone.push(KEY_FOLLOW_SUSPENDED);
        }
        if gone.is_empty() {
            return Ok(());
        }
        core.safety.write(&[], &gone)?;
        core.follow_touched = true;
        if following {
            core.follower = None;
            core.follow_status = None;
            core.follow_note = None;
            core.follow_last = None;
            self.inner.nav_pub.set_active(None);
            self.inner.emit(EngineEvent::Follow(None));
        }
        self.inner.send_gps_request(&mut core);
        if suspended {
            core.suspended = None;
            self.inner.nav_pub.drop_suspended();
        }
        Ok(())
    }

    /// Follow route `id` from its first point. The status is available from
    /// the next usable fix on.
    pub fn activate_route(&self, id: Uuid) -> Result<()> {
        // Read the route on `aux` first and let go of it: `core` is never
        // taken while `aux` is held.
        let route = self.get_route(id)?;
        let info = active_info(&route);
        let mut core = lock_core(&self.inner.core);
        if core.mob.is_active() {
            return Err(EngineError::InvalidInput("Clear the MOB first".into()));
        }
        core.follow_touched = true;
        core.follower = Some(RouteFollower::new(route, DEFAULT_ARRIVAL_RADIUS_NM));
        core.follow_status = None;
        core.follow_note = None;
        core.follow_last = None;
        save_follow(&mut core, (self.inner.clock)());
        self.inner.nav_pub.set_active(Some(info));
        self.inner.emit(EngineEvent::Follow(None));
        self.inner.send_gps_request(&mut core);
        Ok(())
    }

    /// Make point `to` of the followed route `route` the next one ("Skip",
    /// and its Undo). `from` is the next point the caller saw: the call is
    /// refused if that, or the route, has changed, and during a MOB. It is
    /// saved at once, so a restart keeps it.
    pub fn go_to_route_point(&self, route: Uuid, from: usize, to: usize) -> Result<()> {
        // The variation takes the model lock, so it is worked out before
        // `core` is taken for good.
        let now = (self.inner.clock)();
        let var = self
            .last_fix()
            .filter(usable_for_nav)
            .map(|f| self.inner.variation_for_fix(&f, now));
        let mut core = lock_core(&self.inner.core);
        core.rebase(now);
        let refused = |why: &str| Err(EngineError::InvalidInput(why.into()));
        // First: a MOB suspends the follower.
        if core.mob.is_active() {
            return refused("Clear the MOB first");
        }
        let Some(f) = core.follower.as_mut().filter(|f| f.route_id() == route) else {
            return refused("This route is not being followed");
        };
        if f.next_index() != from {
            return refused("The next point has changed");
        }
        if to >= f.route().points.len() {
            return refused("No such point");
        }
        f.go_to(to);
        core.follow_touched = true;
        core.follow_status = None;
        // The status from the last fix, if it is good enough and not old:
        // an old one is where the boat was, and must not count as an
        // arrival. Else it comes with the next fix.
        let old = core.position_is_old(now);
        let fix = core.last_fix.clone().filter(|f| !old && usable_for_nav(f));
        match fix {
            Some(fix) => {
                let sog_kn = core.motion.current().sog_kn;
                self.inner
                    .follow_fix(&mut core, &fix, sog_kn, var.flatten(), now);
            }
            None => self.inner.emit(EngineEvent::Follow(None)),
        }
        // After the fix, which may have set the first leg's start.
        save_follow(&mut core, now);
        Ok(())
    }

    /// Index of the followed route's next point, with or without a fix.
    pub fn active_route_next(&self) -> Option<usize> {
        lock_core(&self.inner.core)
            .follower
            .as_ref()
            .map(RouteFollower::next_index)
    }

    // Man overboard.

    /// Press MOB. Never fails and never waits for the store: the new state
    /// is sent as an event before anything is written. The mark comes from
    /// a device fix received in the last 30 s, else from the simulator (on
    /// land, with no device fix since it started), else it stays pending.
    /// The first press suspends the route being followed and starts a track
    /// if none records; the track goes to main through the track queue.
    pub fn mark_mob(&self) -> MobState {
        let now = (self.inner.clock)();
        self.inner.refresh_mob_var(now);
        let mut core = lock_core(&self.inner.core);
        core.rebase(now);
        let was_active = core.mob.is_active();
        // Simulator fixes are out for this press once a device fix came since
        // the simulator started, or the MOB's own latch is already set.
        let sim_excluded = core.device_since_sim_start || (was_active && core.mob_sim_latched_out);
        let last_known = if sim_excluded {
            // Never a simulated position.
            core.last_device_fix
                .as_ref()
                .filter(|(f, _)| finite_pos(f.pos))
                .map(|(f, received_at)| LastKnown {
                    pos: f.pos,
                    received_at: *received_at,
                })
        } else {
            match (&core.last_fix, core.last_fix_at) {
                (Some(f), Some(received_at)) if finite_pos(f.pos) => Some(LastKnown {
                    pos: f.pos,
                    received_at,
                }),
                _ => None,
            }
        };
        let ctx = PressContext {
            device: core.last_device_fix.clone(),
            sim: if sim_excluded {
                None
            } else {
                core.sim.as_ref().map(|s| s.fix_at(now))
            },
            last_known,
        };
        let id = core.mob.press(now, ctx);
        core.mob_gen += 1;
        // Simulator fixes reach MOB only on land. Once the latch is set, or
        // a device fix made the mark, a later press (or a simulator restart)
        // never lets them back in.
        let device_mark = match core.mob.state() {
            MobState::Active(a) => a
                .marks
                .iter()
                .any(|m| m.id == id && m.source == Some(FixSource::Device)),
            MobState::Inactive => false,
        };
        core.mob_sim_latched_out = sim_excluded || core.sim.is_none() || device_mark;
        // The first press suspends the route (the state shows its name).
        let suspended_now = !was_active && core.follower.is_some();
        if suspended_now {
            core.follow_touched = true;
            core.suspended = core.follower.take();
            core.follow_status = None;
            self.inner.nav_pub.suspend_active();
        }
        let state = self.inner.mob_view(&core, now);
        // Before the save, so the marks and the track go in one write. It
        // only queues for main, so it cannot fail or wait; before the first
        // send, so one GPS request says both MOB and recording.
        start_mob_track(&mut core, &self.inner.tracks, now);
        self.inner.send_mob(&mut core, now, true);
        if suspended_now {
            self.inner.emit(EngineEvent::Follow(None));
        }
        // The safety save comes last, with a short wait for a busy file. A
        // failed save is sent again with its error and retried by the tick.
        let save_failed = self.inner.save_mob(&mut core, now);
        // The follow move comes after the MOB save: a kill in between leaves
        // the MOB and a `follow`, which open reads as suspended. If the save
        // failed (a busy file, already waited on) the move is not tried in
        // this press: the tick's reconcile does it.
        if suspended_now {
            core.follow_note = None;
            if save_failed {
                core.follow_last = None;
                follow_failed(
                    &mut core,
                    now,
                    "could not save the suspended route",
                    &EngineError::Store("the MOB could not be saved first".into()),
                );
            } else {
                suspend_saved_follow(&mut core, now);
            }
        }
        self.inner.send_mob(&mut core, now, false);
        // The first event is the state the press made, returned as sent.
        state
    }

    /// Stop the sound for every cause raised now. Not a clear.
    pub fn silence_mob(&self) {
        let now = (self.inner.clock)();
        let mut core = lock_core(&self.inner.core);
        core.rebase(now);
        core.mob.silence();
        core.mob_gen += 1;
        self.inner.mob_changed(&mut core, now);
    }

    /// Point the guidance at mark `id`. `NotFound` for an unknown mark.
    pub fn set_mob_target(&self, id: Uuid) -> Result<()> {
        let now = (self.inner.clock)();
        let mut core = lock_core(&self.inner.core);
        core.rebase(now);
        core.mob.set_target(id)?;
        core.mob_gen += 1;
        self.inner.mob_changed(&mut core, now);
        Ok(())
    }

    /// Put mark `id` at `to` ("we can see them, here"); the old position is
    /// kept in the mark's history.
    pub fn move_mob_mark(&self, id: Uuid, to: LatLon) -> Result<()> {
        let now = (self.inner.clock)();
        let mut core = lock_core(&self.inner.core);
        core.rebase(now);
        core.mob.move_mark(id, to, now)?;
        core.mob_gen += 1;
        self.inner.mob_changed(&mut core, now);
        Ok(())
    }

    /// Take back the last [`Engine::move_mob_mark`] of mark `id` (see
    /// [`MobWatch::undo_move`]).
    pub fn undo_mob_move(&self, id: Uuid) -> Result<()> {
        let now = (self.inner.clock)();
        let mut core = lock_core(&self.inner.core);
        core.rebase(now);
        core.mob.undo_move(id, now)?;
        core.mob_gen += 1;
        self.inner.mob_changed(&mut core, now);
        Ok(())
    }

    /// Clear the MOB: every mark is kept as a waypoint.
    ///
    /// Each mark is upserted as a waypoint in main (named
    /// `MOB {n} {HH:MM}` from the local time of its press, symbol `mob`, the
    /// mark's id as id, so a retry never duplicates), with `core` released;
    /// then the saved MOB is deleted from the safety file. A mark whose
    /// position is still pending is saved at its last known position, with
    /// a note; one with neither is skipped and named in
    /// the report. If a step fails the MOB stays
    /// active and the error is returned. With no MOB active this does
    /// nothing. A route suspended by the MOB is offered in the report and
    /// kept until `resume_suspended_route` or `discard_suspended_route`.
    ///
    /// The track man overboard started stops and is kept, and a track it
    /// displaced records again; a track the person started goes on. The
    /// report says whether the stopped track is saved: finding out can take
    /// up to a second after the MOB is cleared, and never fails the clear.
    ///
    /// `utc_offset_min` is the device's offset from UTC (east positive),
    /// used only for the saved marks' names (see [`mob_mark_name`]). No
    /// value makes the clear fail.
    pub fn clear_mob(&self, utc_offset_min: i32) -> Result<MobClearReport> {
        let mut saved = false;
        let result = self.clear_mob_saving(utc_offset_min, &mut saved);
        // The kept marks are new marks: the app asks for them again. Also
        // when the clear then failed, as they are saved all the same.
        if saved {
            let _core = lock_core(&self.inner.core);
            self.inner.emit(EngineEvent::DataChanged);
        }
        result
    }

    /// [`Engine::clear_mob`]; sets `saved` once a mark is in main.
    fn clear_mob_saving(&self, utc_offset_min: i32, saved: &mut bool) -> Result<MobClearReport> {
        // The order (spec 4.2): copy the marks under `core`; save them in
        // main with `core` released (never wait for main under `core`);
        // then under `core` delete the MOB, unless it moved meanwhile.
        // The time is read each time `core` is taken: main may have kept
        // the clear waiting, and a stale time would look like a clock step.
        let busy = || EngineError::InvalidInput("The MOB changed during Clear; try again".into());
        let (mut core, plan, now, track) = 'tries: {
            for _ in 0..CLEAR_TRIES {
                let now = (self.inner.clock)();
                let mut core = lock_core(&self.inner.core);
                core.rebase(now);
                let Some(plan) = self.inner.plan_clear(&mut core, now, utc_offset_min)? else {
                    return Ok(MobClearReport::default());
                };
                drop(core);
                // Nothing to save (every mark has no position): main is
                // not needed, so a broken main cannot block the clear.
                if !plan.waypoints.is_empty() {
                    let mut data = lock_data(&self.inner.data);
                    self.inner.pause_in_main();
                    data.store()
                        .and_then(|s| s.save_waypoints(&plan.waypoints))?;
                    *saved = true;
                }
                let pause = lock(&self.inner.clear_pause).clone();
                if let Some(f) = pause {
                    f();
                }
                let now = (self.inner.clock)();
                let mut core = lock_core(&self.inner.core);
                core.rebase(now);
                if core.mob_gen != plan.seen_gen {
                    // A mark pressed after Clear is a newer emergency: it
                    // is never cleared. The marks saved so far stay.
                    let new_press = match core.mob.state() {
                        MobState::Active(a) => {
                            a.marks.iter().any(|m| !plan.mark_ids.contains(&m.id))
                        }
                        MobState::Inactive => false,
                    };
                    if new_press {
                        return Err(busy());
                    }
                    continue;
                }
                // The MOB leaves the safety file together with the
                // unreadable copy, in one write.
                let set: Vec<(&str, &str)> = plan
                    .extra
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                let track = write_clear(&mut core, &set, now)?;
                // The old backup file goes only after that write, and only
                // when this MOB came from it: a file never read (the safety
                // file was locked) may hold a MOB nobody has seen. If it
                // cannot go, the clear fails and the file stays, so the next
                // Clear tries again.
                if core.mob_sidecar_pending {
                    if let Err(e) = mob_sidecar::remove(&core.mob_sidecar) {
                        // The MOB stays: its track is written back as live.
                        core.mob_track_dirty = core.mob_track.is_some();
                        self.inner.save_mob_track(&mut core, now);
                        return Err(EngineError::Store(format!(
                            "cannot remove the MOB backup file: {e}"
                        )));
                    }
                    core.mob_sidecar_pending = false;
                }
                core.mob_gen += 1;
                // The loss has been seen and answered: the marker goes.
                // If it cannot, the next start sounds again (fail safe).
                if core.safety_lost {
                    match core.safety.delete_meta(META_LOST) {
                        Ok(()) => core.safety_lost = false,
                        Err(e) => eprintln!("dhruva: could not clear the lost marker: {e}"),
                    }
                }
                break 'tries (core, plan, now, track);
            }
            return Err(busy());
        };
        let mut report = plan.report;
        report.resume_route = core
            .suspended
            .as_ref()
            .map(|f| (f.route_id(), f.route_name().to_string()));
        core.mob = MobWatch::new();
        core.mob_sim_latched_out = false;
        core.mob_var = None;
        core.mob_save_error = None;
        core.mob_next_save_retry = None;
        core.mob_restored = false;
        core.mob_state_lost = false;
        core.mob_restore_error = None;
        core.mob_unreadable_json = None;
        core.mob_unreadable_copied = false;
        let stopped = match track {
            ClearTrack::Ours { id, written } => {
                self.inner.end_mob_track(&mut core);
                // Not written with the MOB: the tick tries again.
                core.mob_track_dirty = !written;
                Some(id)
            }
            // The person's live track carries on; an ended one is kept.
            ClearTrack::NotOurs => {
                if core.mob_track.as_ref().is_some_and(|t| !t.ended) {
                    set_mob_track(&mut core, None);
                }
                None
            }
        };
        self.inner.send_mob(&mut core, now, true);
        drop(core);
        // The MOB is cleared: nothing below can fail the clear.
        if let Some(id) = stopped {
            report.track = self.inner.stopped_track(id);
        }
        Ok(report)
    }

    /// Why the saved MOB could not be restored on open, if so. Cleared by
    /// `clear_mob`.
    pub fn mob_restore_error(&self) -> Option<String> {
        lock_core(&self.inner.core).mob_restore_error.clone()
    }

    /// Bring back the route that the MOB suspended. `NotFound` if there is
    /// none (also after a restart); refused while a MOB is active.
    pub fn resume_suspended_route(&self) -> Result<()> {
        let mut core = lock_core(&self.inner.core);
        if core.mob.is_active() {
            return Err(EngineError::InvalidInput("Clear the MOB first".into()));
        }
        core.follow_touched = true;
        let follower = core.suspended.take().ok_or(EngineError::NotFound)?;
        core.follower = Some(follower);
        core.follow_status = None;
        resume_saved_follow(&mut core, (self.inner.clock)());
        self.inner.nav_pub.resume_active();
        self.inner.emit(EngineEvent::Follow(None));
        self.inner.send_gps_request(&mut core);
        Ok(())
    }

    /// Drop the route the MOB suspended.
    pub fn discard_suspended_route(&self) {
        let mut core = lock_core(&self.inner.core);
        core.follow_touched = true;
        core.suspended = None;
        // Also removes a `follow` the press could not move.
        reconcile_follow(&mut core, (self.inner.clock)());
        self.inner.nav_pub.drop_suspended();
    }

    pub fn mob_state(&self) -> MobState {
        let now = (self.inner.clock)();
        self.inner.refresh_mob_var(now);
        let core = lock_core(&self.inner.core);
        self.inner.mob_view(&core, now)
    }

    /// Test hook: wait until every track op queued so far is in the main
    /// file. False on timeout.
    #[doc(hidden)]
    pub fn flush_tracks(&self, timeout: std::time::Duration) -> bool {
        self.inner.tracks.flush(timeout)
    }

    /// Test hook: track points dropped because the queue was full.
    #[doc(hidden)]
    pub fn track_points_dropped(&self) -> u64 {
        self.inner.tracks.dropped()
    }

    /// Test hook: the most ops the track queue holds.
    #[doc(hidden)]
    pub fn set_track_queue_max(&self, n: usize) {
        self.inner.tracks.set_max(n);
    }

    /// Test hook: how long the track writer waits after a failed write.
    #[doc(hidden)]
    pub fn set_track_retry(&self, d: std::time::Duration) {
        self.inner.tracks.set_retry(d);
    }

    /// Test hook: `pause` runs in `start_track` after the track row is made
    /// and before `core` is taken.
    #[doc(hidden)]
    pub fn set_start_track_pause(&self, pause: Option<Arc<dyn Fn() + Send + Sync>>) {
        *lock(&self.inner.start_track_pause) = pause;
    }

    /// Test hook: `f` runs in `clear_mob` after the marks are saved in main
    /// and before the MOB is deleted, with no lock held.
    #[doc(hidden)]
    pub fn pause_clear_after_waypoints(&self, f: Option<Arc<dyn Fn() + Send + Sync>>) {
        *lock(&self.inner.clear_pause) = f;
    }

    /// Test hook: `pause` runs in `clear_mob` and `delete_route` where they
    /// would wait on main (the `data` lock held), so a test can look at
    /// what else is held then.
    #[doc(hidden)]
    pub fn set_main_pause(&self, pause: Option<InstallPause>) {
        *lock(&self.inner.main_pause) = pause;
    }

    /// Test hook: some thread holds the `core` lock now.
    #[doc(hidden)]
    pub fn core_held(&self) -> bool {
        matches!(
            self.inner.core.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }

    /// Test hook: while on, `delete_route` returns `Err` once it has
    /// stopped following, before the route is deleted, as a crash would.
    #[doc(hidden)]
    pub fn stop_route_delete_after_follow(&self, on: bool) {
        self.inner.stop_route_delete.store(on, Ordering::SeqCst);
    }

    /// Test hook: `pause` runs inside the next chart installs, with `charts`
    /// held and `core` not.
    #[doc(hidden)]
    pub fn set_install_pause(&self, pause: Option<InstallPause>) {
        *lock(&self.inner.install_pause) = pause;
    }

    /// Test hook: the next run of tick stage `stage` panics once, with the
    /// engine lock held.
    #[doc(hidden)]
    pub fn inject_tick_panic(&self, stage: TickStage) {
        *lock(&self.inner.tick_panic) = Some(stage);
    }

    pub fn deactivate_route(&self) {
        let mut core = lock_core(&self.inner.core);
        // Following stops either way. A failed delete is tried again by the
        // tick. An unreadable saved `follow` goes too.
        core.follow_touched = true;
        core.follower = None;
        core.follow_status = None;
        core.follow_note = None;
        core.follow_last = None;
        reconcile_follow(&mut core, (self.inner.clock)());
        self.inner.nav_pub.set_active(None);
        self.inner.emit(EngineEvent::Follow(None));
        self.inner.send_gps_request(&mut core);
    }

    /// Id of the route being followed, if any. A copy of the route is kept
    /// in the safety file, so following comes back after a restart.
    pub fn active_route_id(&self) -> Option<Uuid> {
        lock_core(&self.inner.core)
            .follower
            .as_ref()
            .map(RouteFollower::route_id)
    }

    /// The route being followed, as the engine has it: its own copy, which
    /// can differ from main (a refused re-activation after an edit) or be
    /// gone from it. The chart draws this, so it shows the points that are
    /// followed. Under `core` only.
    pub fn active_route(&self) -> Option<Route> {
        lock_core(&self.inner.core)
            .follower
            .as_ref()
            .map(|f| f.route().clone())
    }

    /// A note about a followed route that came back after a restart, until
    /// `deactivate_route` or a new `activate_route`.
    pub fn follow_note(&self) -> Option<String> {
        lock_core(&self.inner.core).follow_note.clone()
    }

    pub fn follow_status(&self) -> Option<FollowStatus> {
        lock_core(&self.inner.core).follow_status.clone()
    }

    // Tracks.

    /// Start recording a new track (stopping any running one). The track
    /// row is written to main now, under `data`; the recording setting goes
    /// through the track queue, in order with the MOB track start.
    ///
    /// A man overboard press that starts its own track while this runs wins:
    /// that track keeps recording and this call fails (the empty track it
    /// made is removed).
    pub fn start_track(&self, name: &str) -> Result<Uuid> {
        let mut data = lock_data(&self.inner.data);
        let store = data.store()?;
        let seq = lock_core(&self.inner.core).mob_track_seq;
        let id = store.start_track(name)?;
        let pause = lock(&self.inner.start_track_pause).clone();
        if let Some(pause) = pause {
            pause();
        }
        {
            let mut core = lock_core(&self.inner.core);
            if core.mob_track_seq == seq {
                core.recording = Some(Recording { id, last: None });
                self.inner.tracks.push(TrackOp::Start {
                    id,
                    name: name.to_string(),
                    started: (self.inner.clock)(),
                });
                core.track_touched = true;
                if core.mob.is_active() {
                    let t = MobTrack::persons(id, (self.inner.clock)());
                    set_mob_track(&mut core, t);
                    self.inner.save_mob_track(&mut core, (self.inner.clock)());
                }
                self.inner.send_gps_request(&mut core);
                return Ok(id);
            }
        }
        // `core` is let go: the empty row is removed under `data` only.
        let removed = store
            .delete_track_begin(id)
            .and_then(|()| store.delete_track_chunk(id, 1).map(|_| ()))
            .and_then(|()| store.delete_track_finish(id));
        if let Err(e) = removed {
            eprintln!("dhruva: could not remove the unused track: {e}");
        }
        Err(EngineError::Store(
            "a man overboard track started; it keeps recording".into(),
        ))
    }

    /// Stop recording. Only `core` is taken: the setting goes through the
    /// track queue.
    pub fn stop_track(&self) -> Result<()> {
        let mut core = lock_core(&self.inner.core);
        let now = (self.inner.clock)();
        core.track_touched = true;
        if core.mob.is_active() {
            end_recording_in_mob(&mut core, now);
            self.inner.save_mob_track(&mut core, now);
        }
        core.recording = None;
        self.inner.tracks.push(TrackOp::Stop);
        self.inner.send_gps_request(&mut core);
        Ok(())
    }

    pub fn recording_track(&self) -> Option<Uuid> {
        lock_core(&self.inner.core).recording.as_ref().map(|r| r.id)
    }

    /// Save a whole track in one transaction, as it is (its id, name and
    /// points; a point without a time is kept without one). Used when a
    /// person approves a draft. It writes on the second connection, so
    /// `core` is not held; an id that exists is refused, never replaced.
    pub fn save_track(&self, t: &Track) -> Result<()> {
        let now = (self.inner.clock)();
        self.inner.aux.get()?.save_track(t, now)
    }

    /// Reads on the second connection: `core` is not held. Points queued
    /// before the call are written first (for up to a second).
    pub fn get_track(&self, id: Uuid) -> Result<Track> {
        self.inner.tracks.flush(TRACK_READ_WAIT);
        self.inner.aux.get()?.get_track(id)
    }

    /// The newest `max` points of the track being recorded, oldest first;
    /// empty when none records. Reads on the second connection: `core` is
    /// not held. Points queued before the call are written first (for up to
    /// a second).
    pub fn recording_path(&self, max: usize) -> Result<Vec<TrackPoint>> {
        let Some(id) = self.recording_track() else {
            return Ok(Vec::new());
        };
        self.inner.tracks.flush(TRACK_READ_WAIT);
        self.inner.aux.get()?.newest_track_points(id, max)
    }

    /// A track records, but no fix it could record has come for
    /// [`POSITION_OLD_AFTER`], or none at all: no GPS, or too poor a GPS.
    pub fn recording_paused(&self) -> bool {
        let mut core = lock_core(&self.inner.core);
        // Read under the lock, so it is never behind `clock_seen`.
        let now = (self.inner.clock)();
        core.rebase(now);
        core.recording.is_some()
            && core
                .last_recordable_at
                .is_none_or(|t| now - t >= POSITION_OLD_AFTER)
    }

    /// Give a track a new name, trimmed; a blank one is refused. Recording
    /// goes on. Points and tracks still queued are written first (for up to
    /// a second), so a track that has only just started is found.
    pub fn rename_track(&self, id: Uuid, name: &str) -> Result<()> {
        let name = new_name(name)?;
        self.inner.tracks.flush(TRACK_READ_WAIT);
        self.inner.aux.get()?.rename_track(id, name)
    }

    /// Reads on the second connection: `core` is not held. Points queued
    /// before the call are written first (for up to a second).
    pub fn list_tracks(&self) -> Result<Vec<TrackSummary>> {
        self.inner.tracks.flush(TRACK_READ_WAIT);
        self.inner.aux.get()?.list_tracks()
    }

    /// Delete a track; deleting the one being recorded stops recording.
    /// `core` is held only to stop the recording; the delete (which can be
    /// long for a big track) runs on the second connection, and `aux` is
    /// taken per chunk so reads on it (the track list) get in between.
    pub fn delete_track(&self, id: Uuid) -> Result<()> {
        // The first write is the one that can fail on a busy main file; a
        // failure keeps the recording.
        self.inner.aux.get()?.delete_track_begin(id)?;
        {
            let mut core = lock_core(&self.inner.core);
            let now = (self.inner.clock)();
            forget_resume(&mut core, id);
            if core.recording.as_ref().is_some_and(|r| r.id == id) {
                core.track_touched = true;
                if core.mob.is_active() {
                    end_recording_in_mob(&mut core, now);
                }
                core.recording = None;
                self.inner.tracks.push(TrackOp::Stop);
                self.inner.send_gps_request(&mut core);
            }
            self.inner.save_mob_track(&mut core, now);
        }
        let mut batch = crate::store::Batcher::new(crate::store::DELETE_CHUNK);
        loop {
            let t = std::time::Instant::now();
            let n = self.inner.aux.get()?.delete_track_chunk(id, batch.size())?;
            batch.observe(t.elapsed());
            if n == 0 {
                break;
            }
            std::thread::sleep(crate::store::DELETE_YIELD);
        }
        self.inner.aux.get()?.delete_track_finish(id)
    }
}

// GPX import and export.
impl Engine {
    /// What a GPX file holds, with duplicates flagged. Parses with no
    /// engine lock; `aux` is taken in short turns for the duplicate checks.
    /// A whole-file error is `BadFile` and names the file.
    pub fn gpx_preview(&self, path: &Path) -> Result<crate::gpx::GpxPreview> {
        self.inner.require_data()?;
        crate::gpx::preview(path, &self.inner.aux)
    }

    /// Import the selected items on a connection of its own, in short
    /// chunks (see `crate::gpx`). `core` is taken only to send
    /// `DataChanged` at the end.
    pub fn gpx_import(
        &self,
        path: &Path,
        sel: &crate::gpx::GpxSelection,
    ) -> Result<crate::gpx::GpxImportReport> {
        // The import has a connection of its own: it must not be the one
        // to touch a main file that cannot be opened.
        self.inner.require_data()?;
        let _one_at_a_time = lock(&self.inner.import_lock);
        let now = (self.inner.clock)();
        let report = crate::gpx::import(
            path,
            sel,
            &self.inner.db_path,
            now,
            &self.inner.import_hooks,
        )?;
        if report.waypoints + report.routes + report.tracks > 0 {
            let _core = lock_core(&self.inner.core);
            self.inner.emit(EngineEvent::DataChanged);
        }
        Ok(report)
    }

    /// How many track points an export of `sel` would hold (the app warns
    /// above the 2,000,000 Dhruva itself reads).
    pub fn gpx_export_point_count(&self, sel: &crate::gpx::ExportSelection) -> Result<usize> {
        self.inner.require_data()?;
        crate::gpx::export_point_count(&self.inner.aux, sel)
    }

    /// Write `sel` as GPX 1.1 to a temp file beside `path`, then rename it
    /// over `path`. Returns how many marks or points were left out because
    /// their position could not be written.
    pub fn gpx_export(&self, sel: &crate::gpx::ExportSelection, path: &Path) -> Result<usize> {
        self.inner.require_data()?;
        // Points queued so far are written first (no engine lock held).
        self.inner.tracks.flush(TRACK_READ_WAIT);
        crate::gpx::export(&self.inner.aux, sel, path)
    }

    /// Test hook: the next import runs `pause` once it has written
    /// `after_rows` rows, inside its open write transaction, so a test can
    /// use the watches while the import holds the main file's write lock.
    #[doc(hidden)]
    pub fn pause_import_in_write(&self, after_rows: usize, pause: InstallPause) {
        let h = &self.inner.import_hooks;
        *h.pause.lock().unwrap_or_else(|e| e.into_inner()) = Some(pause);
        h.pause_at.store(after_rows, Ordering::SeqCst);
    }

    /// Test hook: the next import fails once it has written `after_rows`
    /// rows.
    #[doc(hidden)]
    pub fn inject_import_failure(&self, after_rows: usize) {
        self.inner
            .import_hooks
            .fail_after
            .store(after_rows, Ordering::SeqCst);
    }

    /// Test hook: `PRAGMA synchronous` of the connection behind `core`,
    /// which saves the anchor watch and the MOB (2 is FULL).
    #[doc(hidden)]
    pub fn store_synchronous(&self) -> i64 {
        lock_core(&self.inner.core).safety.synchronous()
    }

    /// Test hook: `PRAGMA wal_autocheckpoint` of the connection behind
    /// `core` (0: its commits never run a checkpoint; -1 while waiting).
    #[doc(hidden)]
    pub fn store_autocheckpoint(&self) -> i64 {
        lock_core(&self.inner.core).safety.autocheckpoint()
    }

    /// Test hook: times the running (or last) import synced the WAL after a
    /// commit, outside the write lock.
    #[doc(hidden)]
    pub fn import_wal_syncs(&self) -> usize {
        self.inner.import_hooks.wal_syncs.load(Ordering::Relaxed)
    }

    /// Test hook: rows the running (or last) import has written so far.
    #[doc(hidden)]
    pub fn import_rows_written(&self) -> usize {
        self.inner.import_hooks.rows.load(Ordering::Relaxed)
    }

    /// Test hook: items and points the running (or last) import has been
    /// handed so far, whether or not it wrote them.
    #[doc(hidden)]
    pub fn import_calls_seen(&self) -> usize {
        self.inner.import_hooks.calls.load(Ordering::Relaxed)
    }

    /// Test hook: the next import stops before its last commit, as a
    /// crash would, and leaves its hidden rows behind.
    #[doc(hidden)]
    pub fn inject_import_crash(&self) {
        self.inner.import_hooks.crash.store(true, Ordering::SeqCst);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The download job stops first: it may be waiting on a scan or the
        // import slot, and must not write after the engine is gone.
        self.inner.downloads.shutdown();
        // Closing the channel wakes the tick thread at once; at most one
        // tick in progress is waited for.
        self.stop.take();
        if let Some(t) = self.ticker.take() {
            let _ = t.join();
        }
        // The data-open thread: its wait between tries ends at once. If it
        // is in the middle of a 5 s wait on a locked file, it is let go (it
        // ends by itself, holding no engine).
        self.data_stop.take();
        if let Some(t) = self.data_thread.take() {
            let st = lock(&self.inner.data_state);
            let (st, _) = self
                .inner
                .data_cv
                .wait_timeout_while(st, DATA_JOIN_WAIT, |s| !s.finished)
                .unwrap_or_else(|e| e.into_inner());
            if st.finished {
                drop(st);
                let _ = t.join();
            }
        }
        // The safety-open thread ends by itself; one still in a 5 s wait on
        // the locked file is let go (it holds no engine).
        self.safety_stop.take();
        if let Some(t) = self.safety_thread.take()
            && t.is_finished()
        {
            let _ = t.join();
        }
        // Then the track writer: it writes what it can in a second.
        self.writer_stop.take();
        self.inner.tracks.wake();
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
    }
}

/// The one planned import that has not started (see `Engine::import_plan`).
struct OpenImport {
    plan: ImportPlan,
}

/// The import the engine knows of (see `Engine::import_state`).
#[derive(Debug, Clone)]
pub enum ImportState {
    /// A job is copying (it may have been started by an earlier engine).
    Running {
        id: String,
        dest: PathBuf,
        snapshot: JobSnapshot,
    },
    /// An import stopped with its staging folder kept; it can resume.
    Stopped(StoppedImport),
}

impl Inner {
    /// Work out what the import of `plan` gave, after its rescan.
    fn keep_import_report(&self, plan: &ImportPlan) {
        let (catalog, errors) = {
            let c = lock(&self.charts);
            (c.catalog.clone(), c.errors.clone())
        };
        let report = crate::import_report::import_report(
            &plan.dest,
            plan.copy.iter().map(|e| e.rel_path.as_str()),
            catalog.charts().into_iter().map(|c| c.path.as_path()),
            &errors,
        );
        *lock(&self.import_report) = Some((plan.id.clone(), report));
    }
}

impl JobObserver for Inner {
    fn progress(&self, id: &str, bytes_done: u64, bytes_total: u64) {
        self.emit(EngineEvent::ImportProgress {
            id: id.to_owned(),
            bytes_done: bytes_done.min(bytes_total),
            bytes_total,
        });
    }

    /// Move the set into place with the catalog quiet, then rescan.
    fn commit(&self, plan: &ImportPlan) -> std::result::Result<PathBuf, import::ImportError> {
        // The first scan does not hold `rescan`: let it end, so it cannot
        // walk an update that is moving files.
        self.wait_first_scan();
        let res = {
            let _rescan = lock(&self.rescan);
            import::commit(plan)
        };
        if res.is_ok() {
            self.rescan_library();
            self.keep_import_report(plan);
        }
        res
    }

    fn ended(&self, id: &str, end: &JobEnd) {
        self.emit(EngineEvent::ImportEnded {
            id: id.to_owned(),
            end: end.clone(),
        });
    }
}

/// Deletes of aborted imports, run off the caller's thread. Tests can hold
/// them, and wait for them.
#[derive(Default)]
struct ImportDeletes {
    /// (held by a test, deletes running).
    state: Mutex<(bool, usize)>,
    cv: Condvar,
}

/// Bytes of the files below `dir` (links are not followed).
fn dir_bytes(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_bytes(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// The chart scan started by `open`. Holds no engine reference while
/// scanning, so dropping the engine is not delayed by it.
#[allow(clippy::too_many_arguments)] // Everything the thread owns; no engine reference.
fn first_scan(
    weak: Weak<Inner>,
    dirs: Vec<PathBuf>,
    library: Vec<PathBuf>,
    library_out: Vec<PathBuf>,
    storage_limited: bool,
    options: ScanOptions,
    builtin_dir: PathBuf,
    panic_hook: bool,
    stale: Vec<PathBuf>,
) {
    // However this ends, a panic included, the scan counts as done: an
    // import waiting for it must not hang.
    let _done = FirstScanEnd(weak.clone());
    // Only the folders named at open: a staging folder of an import started
    // since is not in the list. Scans skip staging folders anyway.
    import::remove_stale(&stale);
    if panic_hook {
        panic!("test hook: the first chart scan panics");
    }
    // After the cleanup: the saved list never names a staging folder, but
    // the charts shown early should not sit beside a folder being deleted.
    let early = show_saved_list(&weak, &dirs, &options, &builtin_dir);
    // Old editions and finished job folders recovery named at open: a
    // whole edition may take a while, so it is deleted here, not in open.
    let later = weak.upgrade().map(|i| i.downloads.take_later());
    if let Some(later) = later {
        crate::downloads::remove_later(later);
    }
    let mut scanned = scan_library(&dirs, &library, storage_limited, &options, &builtin_dir);
    add_library_out(&mut scanned, &library_out);
    let Some(inner) = weak.upgrade() else { return };
    // Nothing changed since the list was saved, errors included: the
    // charts shown are the charts, and stay (with their open files and
    // drawn tiles).
    let kept = early
        .filter(|(_, errors)| scanned.same_as_list && *errors == scanned.errors)
        .map(|(catalog, _)| catalog);
    match &kept {
        Some(catalog) => scanned.catalog = catalog.clone(),
        None => inner.apply_cm93_offsets(&scanned.catalog),
    }
    let drawn = match &kept {
        Some(_) => DrawErrors::default(),
        None => {
            let (failed, cm93) = lock(&inner.charts).draw_errors();
            recheck(failed, cm93, &scanned.catalog)
        }
    };
    let pause = lock(&inner.install_pause).clone();
    let fresh = {
        // The install holds `charts` only (see `set_chart_dirs`).
        let mut c = lock(&inner.charts);
        // A `set_chart_dirs` since `open` has installed newer charts. Other
        // generation bumps (settings) do not count: the renderer is built
        // here, from the settings as they are now.
        let fresh = !c.scanned;
        if fresh {
            c.scanned_dirs = dirs.clone();
        }
        if fresh && kept.is_some() && Arc::ptr_eq(&c.catalog, &scanned.catalog) {
            // Its errors are the list's; cells that failed since stay.
            c.scanned = true;
        } else if fresh {
            c.install(
                scanned.catalog.clone(),
                scanned.errors,
                drawn,
                pause.as_deref(),
            );
        }
        fresh
    };
    let installed = fresh.then(|| {
        // `data` first, then `charts`: settling may save the group.
        let mut data = lock_data(&inner.data);
        let mut c = lock(&inner.charts);
        match data.store() {
            Ok(store) => {
                c.settle_after_install(&scanned.unreadable, store, &inner.db_path);
                c.tidy_after_scan(store, &inner.db_path);
            }
            // As `set_chart_dirs` reports it.
            Err(e) => c.errors.push((inner.db_path.clone(), e.to_string())),
        }
        c.renderer.clone()
    });
    if let Some(renderer) = installed {
        warm(renderer);
        inner.emit(EngineEvent::ChartsChanged);
        // Not while a `set_chart_dirs` scans: its new cells are not in
        // this catalog. If one has installed since, this catalog is no
        // longer the chart set, and that scan has pruned already.
        let _rescan = lock(&inner.rescan);
        let current = lock(&inner.charts).catalog.clone();
        if Arc::ptr_eq(&current, &scanned.catalog) {
            prune(&scanned.catalog, scanned.complete, &options);
        }
    }
}

/// Marks the first chart scan done when dropped, on every exit.
struct FirstScanEnd(Weak<Inner>);

impl Drop for FirstScanEnd {
    fn drop(&mut self) {
        if let Some(inner) = self.0.upgrade() {
            lock(&inner.charts).first_scan_done = true;
            inner.first_scan.notify_all();
        }
    }
}

/// What `show_saved_list` showed: the catalog and its errors.
type Shown = (Arc<Catalog>, Vec<(PathBuf, String)>);

/// Before the first scan: show the charts of the saved chart list (none is
/// opened until drawn) and the built-in base map, so the screen is never
/// blank and the first chart shows as soon as its own file is read. Only
/// while no scan has been installed. Sets no `scanned`, settles no group
/// and prunes nothing: the scan that follows does all of that. Returns the
/// catalog shown and the errors listed with it, if it came from the list.
fn show_saved_list(
    weak: &Weak<Inner>,
    dirs: &[PathBuf],
    options: &ScanOptions,
    builtin_dir: &Path,
) -> Option<Shown> {
    let saved = Catalog::from_saved_list(dirs, options);
    let from_list = saved.is_some();
    let (mut catalog, mut errors) = match saved {
        Some(s) => (s.catalog, s.errors),
        None => (Catalog::default(), Vec::new()),
    };
    match builtin_basemap::open(builtin_dir) {
        Ok(b) => catalog.add_builtin(Arc::new(b)),
        Err(e) => errors.push((builtin_dir.to_path_buf(), e.to_string())),
    }
    let catalog = Arc::new(catalog);
    let inner = weak.upgrade()?;
    inner.apply_cm93_offsets(&catalog);
    let shown = {
        let mut c = lock(&inner.charts);
        let shown = !c.scanned;
        if shown {
            c.install_early(catalog.clone(), errors.clone());
        }
        shown
    };
    if shown {
        inner.emit(EngineEvent::ChartsChanged);
    }
    let pause = inner.before_chart_scan.clone();
    drop(inner);
    if let Some(p) = pause {
        p();
    }
    (shown && from_list).then_some((catalog, errors))
}

/// Tracks filled per lock of `aux`: small, so list calls never wait behind
/// a long batch.
const BACKFILL_BATCH: usize = 5;

/// Fill in stored track lengths, `BACKFILL_BATCH` tracks per turn, until none are left.
/// Holds the engine only while a batch runs, so it never delays a drop.
fn backfill_loop(weak: Weak<Inner>) {
    loop {
        let Some(inner) = weak.upgrade() else { return };
        let batch = inner
            .aux
            .get()
            .and_then(|a| a.backfill_track_lengths(BACKFILL_BATCH));
        drop(inner);
        match batch {
            Ok(0) => return,
            Ok(_) => {}
            Err(e) => {
                eprintln!("dhruva: track length backfill stopped: {e}");
                return;
            }
        }
    }
}

/// Rows deleted per turn of the import cleanup.
const IMPORT_CLEANUP_CHUNK: usize = 5_000;

/// Delete the rows of unfinished imports, one chunk per turn, with a pause
/// between turns (as `delete_track` does) so `core` writes such as MOB saves
/// and track points are never starved. Holds the engine only while a chunk
/// runs, so it never delays a drop and ends soon after one.
fn import_cleanup_loop(weak: Weak<Inner>, ids: Vec<String>) {
    let mut batch = crate::store::Batcher::new(IMPORT_CLEANUP_CHUNK);
    loop {
        let Some(inner) = weak.upgrade() else { return };
        let t = std::time::Instant::now();
        let n = inner
            .aux
            .get()
            .and_then(|a| a.delete_unfinished_imports(batch.size(), &ids));
        batch.observe(t.elapsed());
        drop(inner);
        match n {
            Ok(0) => return,
            Ok(_) => std::thread::sleep(crate::store::DELETE_YIELD),
            Err(e) => {
                eprintln!("dhruva: unfinished import cleanup stopped: {e}");
                return;
            }
        }
    }
}

/// How long `Engine::open` waits for the first try at main.
const OPEN_WAIT: std::time::Duration = std::time::Duration::from_millis(600);
/// The wait between tries at a main file that is locked.
const DATA_RETRY: std::time::Duration = std::time::Duration::from_secs(10);
/// How long `Drop` waits for the data-open thread before it lets go of it.
const DATA_JOIN_WAIT: std::time::Duration = std::time::Duration::from_millis(500);
/// How long "start a new data file" waits for the track writer to let go of
/// the old file.
const WRITER_RELEASE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Marks the data-open thread as ended, however it ends.
struct DataThreadEnd(Weak<Inner>);

impl Drop for DataThreadEnd {
    fn drop(&mut self) {
        if let Some(inner) = self.0.upgrade() {
            let mut st = lock(&inner.data_state);
            st.tried = true;
            st.finished = true;
            drop(st);
            inner.data_cv.notify_all();
        }
    }
}

/// The thread `dhruva-data-open`: opens the main file (waiting up to 5 s on
/// a lock), brings it and the safety file into step (`split`), and does the
/// rest of what needs main. A damaged file is never retried; a locked one is
/// tried again every `DATA_RETRY`. It holds no engine reference while it
/// waits on main's lock, on the opening of the safety file or between
/// tries, so dropping the engine is not delayed by those. The split itself
/// holds one (it needs `data`) while its safety write waits on a lock, up
/// to 5 s; `Drop` does not wait for it longer than `DATA_JOIN_WAIT`.
fn data_open_loop(
    weak: Weak<Inner>,
    stop: Receiver<()>,
    db_path: PathBuf,
    safety_path: PathBuf,
    before_split: Option<InstallPause>,
    core_new: bool,
) {
    let _end = DataThreadEnd(weak.clone());
    let mut first = true;
    let mut opened = false;
    let mut split_done = false;
    // A connection to the safety file of this thread's own, for `split`: it
    // never takes `core`.
    let mut safety: Option<SafetyStore> = None;
    loop {
        if !opened {
            let attempt = open_main(&db_path);
            // The safety file's open can wait on a lock (up to 5 s): no
            // engine is held meanwhile.
            let paired = matches!(&attempt, MainOpen::Open { created: true, .. })
                && ensure_safety(&safety_path, &mut safety)
                    .is_some_and(|s| s.is_new().is_ok_and(|new| !new));
            let Some(inner) = weak.upgrade() else { return };
            match attempt {
                MainOpen::Open { store, .. } => {
                    inner.install_main(store, paired, first);
                    opened = true;
                }
                MainOpen::Down(err) => {
                    let retry = !err.can_start_new;
                    let data = lock_data(&inner.data);
                    // Set before the app hears of the failure. If the file
                    // opens later, `install_main` replaces it.
                    lock(&inner.charts).s52_restore_error = Some(S52_UNAVAILABLE.to_string());
                    inner.set_slot(data, DataSlot::Unavailable(err));
                    if !retry {
                        // Main is damaged, so the split will never run. A
                        // safety file that is still new may have lost what
                        // main's pairing says it held: sound now.
                        sound_if_safety_new(&inner, &safety_path, &mut safety);
                    }
                    if first {
                        inner.first_try_done();
                        first = false;
                    }
                    if !retry {
                        return;
                    }
                }
            }
        }
        if opened && !split_done {
            if let Some(pause) = &before_split {
                pause();
            }
            split_done = run_split(&weak, &safety_path, &mut safety, core_new);
        }
        if opened && first {
            if let Some(inner) = weak.upgrade() {
                inner.first_try_done();
            }
            first = false;
        }
        if opened && split_done {
            return;
        }
        let wait = match weak.upgrade() {
            Some(inner) => {
                std::time::Duration::from_millis(inner.data_retry_ms.load(Ordering::Relaxed).max(1))
            }
            None => return,
        };
        match stop.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {}
            _ => return,
        }
    }
}

/// Main is damaged and the safety file is new (never migrated): whatever
/// state there was is out of reach, whether main was version 4 or paired.
/// Record the loss in the safety file (also setting `migrated`, so that
/// pairing a new main later does not alarm a second time) and sound.
fn sound_if_safety_new(inner: &Arc<Inner>, path: &Path, safety: &mut Option<SafetyStore>) {
    // A read error or a locked file is covered by the open itself.
    if inner.data_thread_blind {
        return;
    }
    let Some(s) = ensure_safety(path, safety) else {
        return;
    };
    if !s.is_new().unwrap_or(false) {
        return;
    }
    if let Err(e) = s.mark_lost((inner.clock)()) {
        eprintln!("dhruva: could not record the loss of the safety state: {e}");
    }
    inner.safety_lost_late();
}

/// The thread's own connection to the safety file, opened when first needed.
fn ensure_safety<'a>(
    path: &Path,
    slot: &'a mut Option<SafetyStore>,
) -> Option<&'a mut SafetyStore> {
    if slot.is_none() {
        match SafetyStore::open(path) {
            Ok(s) => *slot = Some(s),
            Err(e) => {
                eprintln!("dhruva: the safety file could not be opened for the split: {e:?}");
                return None;
            }
        }
    }
    slot.as_mut()
}

/// Bring the safety file and main into step. True when done; false when it
/// must be tried again (the error is logged). Takes `data`, never `core`,
/// while it writes; `core` is taken after, to restore what the split copied.
fn run_split(
    weak: &Weak<Inner>,
    safety_path: &Path,
    safety: &mut Option<SafetyStore>,
    core_new: bool,
) -> bool {
    // Opening the safety file can wait on a lock: no engine is held meanwhile.
    let Some(safety) = ensure_safety(safety_path, safety) else {
        return false;
    };
    let Some(inner) = weak.upgrade() else {
        return true;
    };
    let now = (inner.clock)();
    let outcome = {
        let mut data = lock_data(&inner.data);
        let Ok(store) = data.store() else {
            return false;
        };
        // Waits as long as the open does, not as a write does.
        safety.with_open_wait(|s| split(s, Some(store), now, None))
    };
    let dropped_mob = match outcome {
        Ok(Ok(out)) => {
            let dropped = out.dropped_mob;
            if out.safety_lost {
                eprintln!("dhruva: the data file was paired with a safety file that is gone");
                // Never waits for main: only `core` is taken.
                inner.safety_lost_late();
            }
            dropped
        }
        Ok(Err(e)) | Err(e) => {
            eprintln!(
                "dhruva: the data file and the safety file could not be paired (will retry): {e}"
            );
            return false;
        }
    };
    // What `core` restored at open is what the file held then. Another
    // engine may have migrated the file since, so the split's own view of
    // "new" is not used.
    if core_new {
        inner.restore_late(dropped_mob);
    }
    true
}

/// What main holds that the engine uses at once.
struct MainSettings {
    recording: Option<Uuid>,
    dirs: Option<Vec<PathBuf>>,
    detail: i8,
    hidden: HashSet<PathBuf>,
    off: HashSet<PathBuf>,
    hidden_unreadable: bool,
    off_unreadable: bool,
    folder_names: HashMap<PathBuf, String>,
    folder_order: Vec<PathBuf>,
    auto_on: bool,
    group: Option<ChartGroup>,
    s52: S52Settings,
    s52_restore_error: Option<String>,
    variation_source: VariationSource,
}

/// Read the settings the engine uses on open. A value that cannot be read
/// is logged and its default is used; nothing is changed in the file,
/// except that a recording id that is not an id is removed.
fn read_main_settings(store: &Store) -> MainSettings {
    let get = |key: &str| {
        store.get_setting(key).unwrap_or_else(|e| {
            eprintln!("dhruva: stored setting {key} could not be read: {e}");
            None
        })
    };
    let recording = match get(KEY_RECORDING) {
        Some(s) => match Uuid::parse_str(&s) {
            Ok(id) => Some(id),
            Err(e) => {
                eprintln!("dhruva: stored recording track id is unreadable ({e}): {s}");
                if let Err(e) = store.delete_setting(KEY_RECORDING) {
                    eprintln!("dhruva: could not remove it: {e}");
                }
                None
            }
        },
        None => None,
    };
    let dirs = get(KEY_CHART_DIRS).and_then(|json| {
        serde_json::from_str::<Vec<PathBuf>>(&json)
            .map_err(|e| eprintln!("dhruva: stored chart folders are unreadable ({e}): {json}"))
            .ok()
    });
    // Unreadable chart settings fall back to their defaults.
    let detail = match get(KEY_DETAIL) {
        Some(s) => s
            .trim()
            .parse::<i8>()
            .ok()
            .filter(|d| DETAIL_RANGE.contains(d))
            .unwrap_or_else(|| {
                eprintln!("dhruva: stored chart detail is unreadable: {s}");
                0
            }),
        None => 0,
    };
    let mut hidden_unreadable = false;
    let hidden: HashSet<PathBuf> = match get(KEY_HIDDEN) {
        Some(json) => serde_json::from_str::<Vec<PathBuf>>(&json)
            .map(|v| v.iter().map(|p| normalise(p)).collect())
            .unwrap_or_else(|e| {
                eprintln!("dhruva: stored hidden charts are unreadable ({e}): {json}");
                hidden_unreadable = true;
                HashSet::new()
            }),
        None => HashSet::new(),
    };
    let mut off_unreadable = false;
    let off: HashSet<PathBuf> = match get(KEY_CHARTS_OFF) {
        Some(json) => serde_json::from_str::<Vec<PathBuf>>(&json)
            .map(|v| v.iter().map(|p| normalise(p)).collect())
            .unwrap_or_else(|e| {
                eprintln!("dhruva: stored chart switches are unreadable ({e}): {json}");
                off_unreadable = true;
                HashSet::new()
            }),
        None => HashSet::new(),
    };
    let folder_names: HashMap<PathBuf, String> = match get(KEY_FOLDER_NAMES) {
        Some(json) => serde_json::from_str::<HashMap<PathBuf, String>>(&json)
            .map(|m| m.into_iter().map(|(k, v)| (normalise(&k), v)).collect())
            .unwrap_or_else(|e| {
                eprintln!("dhruva: stored chart folder names are unreadable ({e}): {json}");
                HashMap::new()
            }),
        None => HashMap::new(),
    };
    let folder_order: Vec<PathBuf> = match get(KEY_FOLDER_ORDER) {
        Some(json) => serde_json::from_str::<Vec<PathBuf>>(&json)
            .map(|v| v.iter().map(|p| normalise(p)).collect())
            .unwrap_or_else(|e| {
                eprintln!("dhruva: stored chart folder order is unreadable ({e}): {json}");
                Vec::new()
            }),
        None => Vec::new(),
    };
    let auto_on = get(KEY_GROUPS_AUTO).as_deref() != Some("false");
    // A stored active group that no longer exists is no group. An automatic
    // one is built from its folder, so it holds before the first scan ends;
    // with the switch off it is no group.
    let group = match get(KEY_GROUP_ACTIVE) {
        Some(id) if auto_group_ids::is_auto(&id) => {
            if auto_on {
                auto_group_ids::auto_group_folder(&id).map(|folder| ChartGroup {
                    name: folder_names
                        .get(&normalise(&folder))
                        .cloned()
                        .unwrap_or_else(|| own_folder_name(&folder)),
                    id,
                    elements: vec![GroupElement {
                        path: folder,
                        excluded: Vec::new(),
                    }],
                })
            } else {
                None
            }
        }
        Some(id) => store.get_chart_group(&id).unwrap_or_else(|e| {
            eprintln!("dhruva: stored chart group {id} is unreadable: {e}");
            None
        }),
        None => None,
    };
    // On failure the stored value is kept (nothing is lost until the user
    // saves) and the defaults are used; the app is told.
    let mut s52_restore_error = None;
    let s52 = match get(KEY_S52) {
        Some(json) => match serde_json::from_str::<S52Settings>(&json)
            .map_err(|e| format!("unreadable ({e})"))
            .and_then(|s| {
                s.validate()
                    .map(|()| s)
                    .map_err(|e| format!("invalid ({e})"))
            }) {
            Ok(s) => s,
            Err(why) => {
                let msg = format!("stored S-52 settings are {why}: {json}");
                eprintln!("dhruva: {msg}");
                s52_restore_error = Some(msg);
                S52Settings::default()
            }
        },
        None => {
            if get(KEY_S52_LOST).is_some() {
                s52_restore_error = Some(S52_REPLACED.to_string());
            }
            S52Settings::default()
        }
    };
    let variation_source = match get(KEY_VARIATION) {
        Some(json) => serde_json::from_str::<VariationSource>(&json)
            .ok()
            .filter(VariationSource::is_valid)
            .unwrap_or_else(|| {
                eprintln!("dhruva: stored variation setting is unreadable: {json}");
                VariationSource::Auto
            }),
        None => VariationSource::Auto,
    };
    MainSettings {
        recording,
        dirs,
        detail,
        hidden_unreadable,
        off_unreadable,
        hidden,
        off,
        folder_names,
        folder_order,
        auto_on,
        group,
        s52,
        s52_restore_error,
        variation_source,
    }
}

/// Mark a new data file that replaced one holding the chart depths, so the
/// app is told after a restart too. A failure is only logged: the warning
/// of this run does not depend on it.
fn mark_s52_lost(store: &Store) {
    if let Err(e) = store.set_setting(KEY_S52_LOST, "true") {
        eprintln!("dhruva: could not record the loss of the chart depths: {e}");
    }
}

impl Inner {
    /// Wait until the first try at main has ended, for up to `timeout`.
    fn wait_for_first_try(&self, timeout: std::time::Duration) {
        let st = lock(&self.data_state);
        let _ = self
            .data_cv
            .wait_timeout_while(st, timeout, |s| !s.tried)
            .unwrap_or_else(|e| e.into_inner());
    }

    /// `DataUnavailable` with the reason while main is not open. Does not
    /// wait for `data`.
    fn require_data(&self) -> Result<()> {
        match &lock(&self.data_state).error {
            Some(e) => Err(EngineError::DataUnavailable(e.message.clone())),
            None => Ok(()),
        }
    }

    /// Put `new` in the slot, whose guard the caller holds: tell the track
    /// writer, close or open the second connection, and tell the app if the
    /// state changed.
    /// Where a call would wait on main: runs the test hook, if any.
    fn pause_in_main(&self) {
        let pause = lock(&self.main_pause).clone();
        if let Some(f) = pause {
            f();
        }
    }

    fn set_slot(&self, mut slot: MutexGuard<'_, DataSlot>, new: DataSlot) {
        let error = match &new {
            DataSlot::Open(_) => None,
            DataSlot::Unavailable(e) => Some(e.clone()),
        };
        *slot = new;
        let changed = {
            let mut st = lock(&self.data_state);
            let changed = st.error != error;
            st.error = error.clone();
            changed
        };
        self.tracks.set_available(error.is_none());
        // `data` and `aux` are never held together.
        drop(slot);
        self.data_cv.notify_all();
        match &error {
            Some(e) => {
                self.aux.set_down(&e.message);
                self.nav_db.set_down(&e.message);
            }
            None => {
                self.aux.set_up();
                self.nav_db.set_up();
            }
        }
        if changed {
            self.emit(EngineEvent::DataStore(error));
        }
    }

    /// The first try at main has ended, with main open or not: read the
    /// charts, start the tide library, and let `open` go on.
    fn first_try_done(self: &Arc<Inner>) {
        self.start_first_scan();
        self.tides
            .start(&DataSettings(&self.data), tide_notify(self));
        lock(&self.data_state).tried = true;
        self.data_cv.notify_all();
    }

    /// Start the first chart scan, on the folders as they are now.
    fn start_first_scan(self: &Arc<Inner>) {
        let dirs = lock(&self.charts).dirs.clone();
        let weak = Arc::downgrade(self);
        // Only the start skips folders unchanged since the list was saved
        // (issue #107); "Rescan charts" and every later scan read them all.
        let options = ScanOptions {
            skip_unchanged_folders: true,
            ..self.scan_options.clone()
        };
        let builtin_dir = self.builtin_dir.clone();
        let library = self.library_dirs();
        let (limited, library_out) = {
            let c = lock(&self.charts);
            (c.storage_limited, c.library_out.clone())
        };
        let panic_hook = self.first_scan_panics;
        let stale = std::mem::take(&mut *lock(&self.stale_staging));
        let spawned = std::thread::Builder::new()
            .name("dhruva-scan".into())
            .spawn(move || {
                first_scan(
                    weak,
                    dirs,
                    library,
                    library_out,
                    limited,
                    options,
                    builtin_dir,
                    panic_hook,
                    stale,
                )
            });
        if let Err(e) = spawned {
            let msg = format!("cannot start chart scan: {e}");
            eprintln!("dhruva: {msg}");
            let mut c = lock(&self.charts);
            c.errors.push((PathBuf::new(), msg));
            c.first_scan_done = true;
            drop(c);
            self.first_scan.notify_all();
        }
    }

    /// Main has opened: take up its settings, put it in the slot and start
    /// what needs it. `notice` says a new file was made where a paired one
    /// had gone. `first` is the first try (the scan then starts from
    /// `first_try_done`); a later one rescans, with the settings main holds.
    fn install_main(self: &Arc<Inner>, store: Store, notice: bool, first: bool) {
        if notice {
            mark_s52_lost(&store);
        }
        let mut settings = read_main_settings(&store);
        // Even if the mark could not be written.
        if notice && settings.s52_restore_error.is_none() {
            settings.s52_restore_error = Some(S52_REPLACED.to_string());
        }
        let library_out = remember_library(
            &store,
            &self.library_dirs(),
            (self.clock)().timestamp_millis(),
        );
        // `data` is held while the settings apply, so a setter cannot be
        // overwritten by an older stored value.
        let data = lock_data(&self.data);
        {
            let mut c = lock(&self.charts);
            c.detail = settings.detail;
            c.hidden = settings.hidden;
            c.off = settings.off;
            c.hidden_unreadable = settings.hidden_unreadable;
            c.off_unreadable = settings.off_unreadable;
            c.folder_names = settings.folder_names;
            c.folder_order = settings.folder_order;
            c.library_out = library_out;
            c.auto_on = settings.auto_on;
            c.group = settings.group;
            c.name_auto_groups();
            c.s52 = settings.s52;
            c.s52_restore_error = settings.s52_restore_error;
            if let Some(d) = &settings.dirs {
                c.dirs = with_library(d.clone(), &self.library_dirs());
            }
            c.rebuild();
            c.drawing_changed();
        }
        {
            let mut core = lock_core(&self.core);
            core.variation_source = settings.variation_source;
            // Plugins read the variation from `nav_pub`, not from `core`:
            // they must see the stored setting, as the app does.
            self.nav_pub.set_variation_source(settings.variation_source);
            if let Some(id) = settings.recording {
                self.take_up_main_recording(&mut core, id, (self.clock)());
            }
            self.send_gps_request(&mut core);
        }
        if notice {
            lock(&self.data_state).notice = Some(MISSING_NOTICE.to_string());
        }
        self.set_slot(data, DataSlot::Open(store));

        // Fill in the length and count of tracks made before schema v3, a
        // few at a time, on the second connection. A failed spawn only
        // leaves that to `list_tracks`.
        let weak = Arc::downgrade(self);
        let _ = std::thread::Builder::new()
            .name("dhruva-backfill".into())
            .spawn(move || backfill_loop(weak));

        // Delete what an import cut short by a crash left behind, a chunk at
        // a time on the second connection. Never inside `open`: 2 million
        // hidden points must not hold up the watches. The ids are read now,
        // from the parent tables only (quick), so an import that starts
        // later is never touched. No ids: no thread.
        let ids = self
            .aux
            .get()
            .and_then(|a| a.unfinished_import_ids())
            .unwrap_or_else(|e| {
                eprintln!("dhruva: could not look for unfinished imports: {e}");
                Vec::new()
            });
        if !ids.is_empty() {
            let weak = Arc::downgrade(self);
            let _ = std::thread::Builder::new()
                .name("dhruva-import-cleanup".into())
                .spawn(move || import_cleanup_loop(weak, ids));
        }
        check_followed_route_exists(self);
        if !first {
            // Main came after the first scan (which used the default
            // folders and did not settle the group): scan again, with what
            // main holds.
            self.tides
                .start(&DataSettings(&self.data), tide_notify(self));
            let dirs = lock(&self.charts).dirs.clone();
            let weak = Arc::downgrade(self);
            let _ = std::thread::Builder::new()
                .name("dhruva-rescan".into())
                .spawn(move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.set_chart_dirs(dirs, false, false);
                    }
                });
        }
    }

    /// The split has copied the old keys into a new safety file: take up
    /// what this run has not already got (a watch armed, a MOB pressed or
    /// Boat GPS set meanwhile is newer and stays).
    ///
    /// `dropped_mob` is the v4 `mob` the split did not copy because a MOB
    /// pressed meanwhile had been saved first (the split kept its text in a
    /// `mob_unreadable*` key). Its marks join the live MOB.
    fn restore_late(&self, dropped_mob: Option<String>) {
        let now = (self.clock)();
        let mut core = lock_core(&self.core);
        let c = &mut *core;
        // Waiting: the thread that opens the file takes up what it holds.
        if !c.safety.is_open() {
            return;
        }
        if c.boat_gps.is_none() {
            c.boat_gps = match c.safety.get(KEY_BOAT_GPS) {
                Ok(Some(v)) if v == "true" => Some(true),
                Ok(Some(v)) if v == "false" => Some(false),
                Ok(_) => None,
                Err(e) => {
                    eprintln!("dhruva: Boat GPS could not be read after the split: {e}");
                    None
                }
            };
        }
        if c.anchor_touched && matches!(c.anchor.state(), AnchorState::Disarmed) {
            // Disarmed by the user in this run, while main was slow: the
            // old watch the split has just copied is older than that. It
            // goes, or the next start would bring it back.
            if let Err(e) = c.safety.delete(KEY_ANCHOR) {
                eprintln!("dhruva: the old anchor watch could not be removed: {e}");
            }
        } else if matches!(c.anchor.state(), AnchorState::Disarmed)
            && c.anchor_restore_error.is_none()
        {
            match c.safety.get(KEY_ANCHOR) {
                Ok(Some(json)) => match serde_json::from_str::<AnchorConfig>(&json) {
                    Ok(cfg) => {
                        if let Err(e) = c.anchor.restore(cfg, now, c.anchor_allowed) {
                            let msg = format!("stored anchor watch not restored: {e}");
                            eprintln!("dhruva: {msg}");
                            c.anchor_restore_error = Some(msg);
                        }
                    }
                    Err(e) => {
                        let msg = format!("stored anchor watch is unreadable ({e}): {json}");
                        eprintln!("dhruva: {msg}");
                        c.anchor_restore_error = Some(msg);
                    }
                },
                Ok(None) => {}
                Err(e) => {
                    eprintln!("dhruva: the anchor watch could not be read after the split: {e}")
                }
            }
        }
        // A MOB that is only the "state lost" alarm for a backup file that
        // could not be used gives way to the MOB the split has now copied.
        let placeholder = c.mob_state_lost && c.mob_gen == 0 && c.mob_unreadable_json.is_none();
        if c.mob_gen == 0 && (!c.mob.is_active() || placeholder) {
            match c
                .safety
                .store()
                .and_then(|st| restore_from_database(st, now))
            {
                Ok(mut r) if r.restored || (r.state_lost && !placeholder) => {
                    if r.restored && placeholder {
                        r.error = Some(format!(
                            "The MOB backup file could not be used and may have held newer \
                             state; showing the saved MOB ({})",
                            c.mob_restore_error.as_deref().unwrap_or("no details")
                        ));
                    }
                    c.mob_restored = r.restored;
                    c.mob_state_lost = r.state_lost;
                    c.mob_restore_error = r.error;
                    c.mob_unreadable_json = r.junk;
                    c.mob_unreadable_key = r.copy_key;
                    c.mob_unreadable_copied = r.copied;
                    c.mob_gen = u64::from(r.restored);
                    c.mob = r.watch;
                    // As on open.
                    if c.mob.is_active() {
                        let stored = c.safety.store().ok().and_then(read_mob_track);
                        self.take_up_mob_track(c, stored, now);
                    }
                }
                Ok(_) => {}
                Err(e) => eprintln!("dhruva: the MOB could not be read after the split: {e}"),
            }
        }
        let mut merged = false;
        if let Some(old) = dropped_mob
            && c.mob.has_marks()
        {
            // The same rule as `merge_safety`: no duplicates, oldest press
            // first, each mark keeps its press time. The old text stays in
            // its copy key. One that cannot be read is only kept.
            let stored = serde_json::from_str::<SavedMob>(&old)
                .ok()
                .filter(saved_mob_is_usable);
            if let Some(st) = stored {
                let marks = merge_marks(st.marks, c.mob.saved().marks);
                c.mob.replace_marks(marks);
                c.mob_gen += 1;
                merged = true;
            }
        }
        if merged {
            // Saved now; a failure is shown and tried again by the tick.
            self.save_mob(&mut core, now);
        }
        self.save_mob_track(&mut core, now);
        self.send_anchor(&mut core, false);
        self.send_mob(&mut core, now, false);
    }

    /// The safety state turned out to be lost after `open` (the file was
    /// missing while main is paired, or another engine found that and left
    /// the marker): sound `StateLost` and set the anchor strip now, from
    /// `core` only. A real MOB already pressed meanwhile is left alone.
    fn safety_lost_late(&self) {
        let now = (self.clock)();
        let mut core = lock_core(&self.core);
        if core.safety_lost {
            return;
        }
        core.safety_lost = true;
        if matches!(core.anchor.state(), AnchorState::Disarmed)
            && core.anchor_restore_error.is_none()
        {
            core.anchor_restore_error = Some(ANCHOR_LOST_TEXT.to_string());
        }
        if !core.mob.is_active() {
            let r = sidecar_lost(SAFETY_UNREADABLE.to_string(), now);
            core.mob_restored = false;
            core.mob_state_lost = true;
            core.mob_restore_error = r.error;
            core.mob_unreadable_json = None;
            core.mob_unreadable_key = None;
            core.mob_unreadable_copied = true;
            core.mob = r.watch;
            core.mob_gen = 0;
            start_mob_track(&mut core, &self.tracks, now);
            self.save_mob_track(&mut core, now);
        }
        self.send_anchor(&mut core, false);
        self.send_mob(&mut core, now, false);
    }

    /// The safety file has opened after a lock: merge what it holds with
    /// what this run did meanwhile, then put it in `core`. Nothing is
    /// installed if a step fails (the caller tries again). A stored `mob`
    /// is never overwritten: while the live MOB has marks, the stored one
    /// is first copied to the next free `mob_unreadable*` key.
    fn merge_safety(&self, mut store: SafetyStore, mut lost: Option<String>) -> Result<()> {
        let now = (self.clock)();
        let mut core = lock_core(&self.core);
        let c = &mut *core;
        // A damaged file was moved aside in this run and the new one could
        // not be opened then: the loss is recorded now, so that no later
        // open (or this one) goes quiet.
        if c.safety_bad_kept && lost.is_none() {
            store.mark_lost(now)?;
            lost = Some(SAFETY_UNREADABLE.to_string());
        }
        // Reads first, so a failure changes nothing.
        let stored_gps = store.get(KEY_BOAT_GPS)?;
        let stored_anchor = store.get(KEY_ANCHOR)?;
        // Never fails the merge. With no stored MOB an unended one is stale.
        let has_mob = store.get(KEY_MOB)?.is_some() || lost.is_some();
        let stored_track = read_mob_track(&store).filter(|t| t.ended || has_mob);
        // The MOB: the only write (and `restore_follow`'s move, if any).
        enum Mob {
            /// The live MOB has marks. They are merged with the stored ones
            /// (if the stored MOB is readable) and saved now.
            Saved {
                /// The stored JSON was copied to this key.
                copied_to: Option<String>,
                /// The stored `mob` could not be read: it is only copied.
                unreadable: bool,
                /// The merged marks, when the stored MOB was readable.
                merged: Option<Vec<MobMark>>,
            },
            /// No marks: what the file holds replaces the placeholder.
            Stored(Box<MobRestore>),
        }
        let mob = if c.mob.has_marks() {
            let mut saved = c.mob.saved();
            let stored = store.get(KEY_MOB)?;
            let readable = stored
                .as_deref()
                .and_then(|j| serde_json::from_str::<SavedMob>(j).ok())
                .filter(saved_mob_is_usable);
            let merged = readable
                .as_ref()
                .map(|st| merge_marks(st.marks.clone(), saved.marks.clone()));
            if let Some(m) = &merged {
                saved.marks = m.clone();
            }
            let json = serde_json::to_string(&saved)
                .map_err(|e| EngineError::Store(format!("cannot write the MOB state: {e}")))?;
            let copied_to = match stored {
                Some(old) if old != json => {
                    let (key, there) = find_unreadable_key(|k| store.get(k), &old)?;
                    if there {
                        store.write(&[(KEY_MOB, json.as_str())], &[])?;
                    } else {
                        store.write(
                            &[(key.as_str(), old.as_str()), (KEY_MOB, json.as_str())],
                            &[],
                        )?;
                    }
                    Some(key)
                }
                Some(_) => None,
                None => {
                    store.set(KEY_MOB, &json)?;
                    None
                }
            };
            Mob::Saved {
                unreadable: copied_to.is_some() && readable.is_none(),
                copied_to,
                merged,
            }
        } else {
            Mob::Stored(Box::new(restore_from_database(&store, now)?))
        };
        let mob_active_after = match &mob {
            Mob::Saved { .. } => true,
            Mob::Stored(r) if r.restored || r.state_lost => true,
            Mob::Stored(_) => lost.is_some() && c.mob.is_active(),
        };
        // Route following, unless this run has changed it.
        let mut follow = if !c.follow_touched && c.follower.is_none() && c.suspended.is_none() {
            Some(restore_follow(&mut store, mob_active_after)?)
        } else {
            None
        };
        // A stored route the user deleted meanwhile is dropped, with its
        // saved copy, in one write.
        if let Some(f) = follow.as_mut() {
            let mut gone: Vec<&str> = Vec::new();
            if f.follower
                .as_ref()
                .is_some_and(|x| c.deleted_routes.contains(&x.route_id()))
            {
                f.follower = None;
                f.note = None;
                f.last = None;
                gone.push(KEY_FOLLOW);
            }
            if f.suspended
                .as_ref()
                .is_some_and(|x| c.deleted_routes.contains(&x.route_id()))
            {
                f.suspended = None;
                gone.push(KEY_FOLLOW_SUSPENDED);
            }
            if !gone.is_empty() {
                store.write(&[], &gone)?;
            }
        }

        // From here on nothing fails.
        if c.boat_gps.is_none() {
            c.boat_gps = match stored_gps.as_deref() {
                Some("true") => Some(true),
                Some("false") => Some(false),
                _ => None,
            };
        }
        if matches!(c.anchor.state(), AnchorState::Disarmed) && !c.anchor_touched {
            match stored_anchor {
                Some(json) => match serde_json::from_str::<AnchorConfig>(&json) {
                    Ok(cfg) => match c.anchor.restore(cfg, now, c.anchor_allowed) {
                        Ok(()) => c.anchor_restore_error = None,
                        Err(e) => {
                            let msg = format!("stored anchor watch not restored: {e}");
                            eprintln!("dhruva: {msg}");
                            c.anchor_restore_error = Some(msg);
                        }
                    },
                    Err(e) => {
                        let msg = format!("stored anchor watch is unreadable ({e}): {json}");
                        eprintln!("dhruva: {msg}");
                        c.anchor_restore_error = Some(msg);
                    }
                },
                None if lost.is_none()
                    && c.anchor_restore_error.as_deref() == Some(ANCHOR_LOST_TEXT) =>
                {
                    c.anchor_restore_error = None;
                }
                None => {}
            }
        }
        match mob {
            Mob::Saved {
                copied_to,
                unreadable,
                merged,
            } => {
                if let Some(m) = merged {
                    c.mob.replace_marks(m);
                    c.mob_gen += 1;
                }
                c.mob_state_lost = false;
                c.mob_save_error = None;
                c.mob_next_save_retry = None;
                c.mob_unreadable_json = None;
                c.mob_unreadable_key = None;
                c.mob_unreadable_copied = false;
                // A MOB that could not be read is told as it is at open; one
                // that was merged needs no strip.
                c.mob_restore_error = match (unreadable, copied_to) {
                    (true, Some(key)) => Some(state_lost_text(&key)),
                    _ => None,
                };
            }
            Mob::Stored(r) if r.restored || r.state_lost => {
                c.mob_restored = r.restored;
                c.mob_state_lost = r.state_lost;
                c.mob_restore_error = r.error;
                c.mob_unreadable_json = r.junk;
                c.mob_unreadable_key = r.copy_key;
                c.mob_unreadable_copied = r.copied;
                c.mob_gen = u64::from(r.restored);
                c.mob = r.watch;
            }
            Mob::Stored(_) => {
                // Nothing stored: the placeholder was only for the lock.
                if lost.is_none() && c.mob.is_active() && !c.mob.has_marks() {
                    c.mob = MobWatch::new();
                    c.mob_state_lost = false;
                    c.mob_restore_error = None;
                    c.mob_save_error = None;
                    c.mob_next_save_retry = None;
                    // The track the placeholder started stops, and the
                    // recording it displaced (if main named one) resumes.
                    // Main may have named an ended man overboard track.
                    if let Some(t) = stored_track.as_ref().filter(|t| t.ended) {
                        remember_ended_mob_track(c, t);
                    }
                    self.end_mob_track(c);
                    set_mob_track(c, None);
                }
            }
        }
        if c.mob.is_active() {
            self.take_up_mob_track(c, stored_track.clone(), now);
        } else if let Some(t) = stored_track.as_ref().filter(|t| t.ended) {
            c.mob_track_ended = Some((t.id, t.resume));
        }
        let mut check_route = false;
        if let Some(f) = follow
            && (f.follower.is_some() || f.suspended.is_some() || f.note.is_some())
        {
            check_route = f.follower.is_some() || f.suspended.is_some();
            c.follower = f.follower;
            c.suspended = f.suspended;
            c.follow_note = f.note;
            c.follow_last = f.last;
            c.follow_status = None;
            publish_follow(&self.nav_pub, c);
        }
        c.deleted_routes.clear();
        c.safety_lost = lost.is_some();
        c.safety_bad_kept = false;
        c.safety = SafetySlot::Open(store);
        if c.mob_track == stored_track {
            c.mob_track_dirty = false;
        }
        self.save_mob_track(c, now);
        self.send_anchor(&mut core, false);
        self.send_mob(&mut core, now, false);
        self.send_gps_request(&mut core);
        drop(core);
        if check_route {
            check_followed_route_exists(self);
        }
        *lock(&self.safety_up) = true;
        self.safety_up_cv.notify_all();
        Ok(())
    }
}

/// Why the safety file could not be opened for use.
enum SafetyWait {
    /// Locked for the whole open wait: try again later, never rename it.
    /// `bad_copy` is set when a damaged file was moved aside just before,
    /// so the loss is real even though no file records it yet.
    Locked {
        why: String,
        bad_copy: Option<PathBuf>,
    },
    /// A newer schema, a disk error: the open fails with it.
    Fatal(EngineError),
}

/// Open the safety file in `path` for the engine. The second value is `Some`
/// when the saved state is gone: the file was damaged (it is kept as
/// `.bad-<time>` and a new one made) or another open recorded a loss that
/// nobody has cleared yet. Its text is the part in brackets of the MOB
/// strip. A locked file is never renamed.
fn open_safety_file(
    path: &Path,
    now: DateTime<Utc>,
    bad_then_locked: bool,
) -> std::result::Result<(SafetyStore, Option<String>), SafetyWait> {
    let fatal = |e: EngineError| SafetyWait::Fatal(e);
    match SafetyStore::open(path) {
        Ok(store) => {
            // A read error here is a loss we cannot see: sound.
            let marked = store.meta(META_LOST).map(|m| m.is_some()).unwrap_or(true);
            Ok((store, marked.then(|| SAFETY_UNREADABLE.to_string())))
        }
        Err(SafetyOpenError::Locked(why)) => Err(SafetyWait::Locked {
            why,
            bad_copy: None,
        }),
        Err(SafetyOpenError::Other(e)) => Err(fatal(e)),
        Err(SafetyOpenError::Corrupt(why)) => {
            eprintln!(
                "dhruva: the safety file is damaged ({why}); keeping it and starting a new one"
            );
            // The file may be gone by now (`NotFound`): then there is
            // nothing to keep, and it is as if it were missing.
            let mut bad_copy = None;
            match crate::safety_store::keep_bad(path, now) {
                Ok(bad) => bad_copy = Some(bad),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(SafetyWait::Locked {
                        why: format!("the damaged safety file could not be moved aside: {e}"),
                        bad_copy: None,
                    });
                }
            }
            let detail = match &bad_copy {
                Some(bad) => format!("{SAFETY_UNREADABLE}; a copy is in {}", bad.display()),
                None => SAFETY_UNREADABLE.to_string(),
            };
            // From here the loss is real even if no file can say so yet.
            let reopened = if bad_then_locked {
                Err(SafetyOpenError::Locked("locked for a test".into()))
            } else {
                SafetyStore::open(path)
            };
            let mut store = match reopened {
                Ok(s) => s,
                Err(SafetyOpenError::Other(e)) => return Err(fatal(e)),
                Err(SafetyOpenError::Locked(why) | SafetyOpenError::Corrupt(why)) => {
                    return Err(SafetyWait::Locked { why, bad_copy });
                }
            };
            // If this fails the engine still sounds; only a later open,
            // that finds no marker, would not.
            if let Err(e) = store.mark_lost(now) {
                eprintln!("dhruva: could not record the loss of the safety file: {e}");
            }
            Ok((store, Some(detail)))
        }
    }
}

/// The thread `dhruva-safety-open`: while the safety file was locked at
/// open, tries it again every `SAFETY_RETRY` and merges it in. Holds no
/// engine reference while it waits or while it opens.
fn safety_open_loop(weak: Weak<Inner>, stop: Receiver<()>, path: PathBuf) {
    loop {
        // The wait is read afresh each 50 ms, so a test can shorten it.
        let started = std::time::Instant::now();
        loop {
            match stop.recv_timeout(std::time::Duration::from_millis(50)) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return,
            }
            let Some(inner) = weak.upgrade() else { return };
            let wait = std::time::Duration::from_millis(
                inner.safety_retry_ms.load(Ordering::Relaxed).max(1),
            );
            drop(inner);
            if started.elapsed() >= wait {
                break;
            }
        }
        let Some(clock) = weak.upgrade().map(|i| i.clock.clone()) else {
            return;
        };
        let opened = open_safety_file(&path, clock(), false);
        let Some(inner) = weak.upgrade() else { return };
        match opened {
            Ok((store, lost)) => match inner.merge_safety(store, lost) {
                Ok(()) => return,
                Err(e) => eprintln!(
                    "dhruva: the safety file opened but could not be merged (will retry): {e}"
                ),
            },
            Err(SafetyWait::Locked { why, .. }) => {
                eprintln!("dhruva: the safety file is still locked: {why}");
            }
            Err(SafetyWait::Fatal(e)) => {
                eprintln!("dhruva: the safety file could not be opened (will retry): {e}");
            }
        }
    }
}

fn tick_loop(weak: Weak<Inner>, stop: Receiver<()>) {
    loop {
        match stop.recv_timeout(TICK) {
            Err(RecvTimeoutError::Timeout) => {}
            // Disconnected (engine dropped) or an explicit stop.
            _ => return,
        }
        let Some(inner) = weak.upgrade() else { return };
        // A panic in one tick must not end the ticks: the GpsLost alarm
        // depends on them.
        if catch_unwind(AssertUnwindSafe(|| inner.tick())).is_err() {
            eprintln!("dhruva: engine tick panicked");
        }
        drop(inner);
    }
}

impl Inner {
    /// Open an import: `root` must be a library folder, no plan may be open,
    /// no job may run and no stopped import wait in any library folder
    /// (but the one named by `resume`). `make` plans it (nothing is written).
    fn open_import(
        &self,
        root: &Path,
        resume: Option<&str>,
        make: impl FnOnce(&Path) -> std::result::Result<ImportPlan, import::ImportError>,
    ) -> Result<ImportPlan> {
        if !self
            .library_dirs()
            .iter()
            .any(|l| normalise(l) == normalise(root))
        {
            return Err(EngineError::InvalidInput(format!(
                "{} is not a Charts folder",
                root.display()
            )));
        }
        let mut slot = lock(&self.import);
        if slot.is_some() {
            return Err(EngineError::ImportBusy);
        }
        // One import at a time across every library folder.
        for lib in self.library_dirs() {
            if import_job::running_in(&lib).is_some() {
                return Err(EngineError::ImportBusy);
            }
            if import::stopped_import(&lib).is_some_and(|s| resume != Some(s.id.as_str())) {
                return Err(EngineError::ImportBusy);
            }
        }
        let plan = make(root)?;
        *slot = Some(OpenImport { plan: plan.clone() });
        Ok(plan)
    }

    /// The job `id`, or `NotFound`.
    fn job(&self, id: &str) -> Result<Arc<import_job::Job>> {
        import_job::get(id).ok_or(EngineError::NotFound)
    }

    /// The job `id`; a plan open under `id` is started first.
    fn job_or_start(self: &Arc<Inner>, id: &str) -> Result<Arc<import_job::Job>> {
        let mut slot = lock(&self.import);
        if slot.as_ref().is_some_and(|o| o.plan.id == id) {
            return self.start_open(&mut slot);
        }
        drop(slot);
        self.job(id)
    }

    /// Start the open plan as a job and attach this engine. On an error the
    /// plan stays open. Called with the plan slot held, so a second caller
    /// finds the job and not a gap.
    fn start_open(
        self: &Arc<Inner>,
        slot: &mut Option<OpenImport>,
    ) -> Result<Arc<import_job::Job>> {
        let open = slot.take().ok_or(EngineError::NotFound)?;
        match import_job::start(open.plan.clone()) {
            Ok(job) => {
                let me = Arc::downgrade(self) as Weak<dyn JobObserver>;
                job.attach(me);
                Ok(job)
            }
            Err(e) => {
                *slot = Some(open);
                Err(match e {
                    import::ImportError::Folder {
                        ref what,
                        ref source,
                    } if what == "import" && source.kind() == std::io::ErrorKind::AlreadyExists => {
                        EngineError::ImportBusy
                    }
                    e => e.into(),
                })
            }
        }
    }

    /// The first chart scan after open has ended.
    pub(crate) fn first_scan_done(&self) -> bool {
        lock(&self.charts).first_scan_done
    }

    /// Wait until the first chart scan has ended.
    pub(crate) fn wait_first_scan(&self) {
        let c = lock(&self.charts);
        drop(
            self.first_scan
                .wait_while(c, |c| !c.first_scan_done)
                .unwrap_or_else(|e| e.into_inner()),
        );
    }

    /// Delete the staging folder of a discarded import on a thread of its
    /// own (here if no thread can be made).
    fn delete_aborted(&self, staging: PathBuf) {
        let deletes = self.import_deletes.clone();
        lock(&deletes.state).1 += 1;
        let run = move || {
            {
                let d = &deletes;
                drop(
                    d.cv.wait_while(lock(&d.state), |s| s.0)
                        .unwrap_or_else(|e| e.into_inner()),
                );
            }
            import::remove_stale(&[staging]);
            lock(&deletes.state).1 -= 1;
            deletes.cv.notify_all();
        };
        let spare = run.clone();
        if std::thread::Builder::new()
            .name("dhruva-import-delete".into())
            .spawn(run)
            .is_err()
        {
            spare();
        }
    }

    /// Run `f` with `rescan` and then the import slot held, the lock order
    /// of `remove_library_set`. `f` is told whether an import is open: a
    /// plan waits, or a job runs in a library folder.
    pub(crate) fn with_library_locked<T>(&self, f: impl FnOnce(bool) -> T) -> T {
        let _rescan = lock(&self.rescan);
        let slot = lock(&self.import);
        let running = self
            .library_dirs()
            .iter()
            .any(|l| import_job::running_in(l).is_some());
        f(slot.is_some() || running)
    }

    /// The charts the catalog has below `dir`, and the scan errors of files
    /// below it (path, message). Holds `charts` for the count only.
    pub(crate) fn charts_below(&self, dir: &Path) -> (u64, Vec<(PathBuf, String)>) {
        let c = lock(&self.charts);
        let added = c
            .catalog
            .charts()
            .iter()
            .filter(|i| i.path.starts_with(dir))
            .count() as u64;
        let errors = c
            .errors
            .iter()
            .filter(|(p, _)| p.starts_with(dir))
            .cloned()
            .collect();
        (added, errors)
    }

    /// The Charts folders now (a copy; the lock is not held after).
    pub(crate) fn library_dirs(&self) -> Vec<PathBuf> {
        self.library
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// `Engine::set_library_dirs`.
    fn set_library_dirs(&self, dirs: Vec<PathBuf>, rescan: bool) -> bool {
        {
            // Lock order: `rescan`, then `data`, then `charts`.
            let _rescan = lock(&self.rescan);
            let old = self.library_dirs();
            let same = old.len() == dirs.len()
                && old
                    .iter()
                    .zip(&dirs)
                    .all(|(a, b)| normalise(a) == normalise(b));
            if same {
                // Still given now: a device that runs for months with the
                // card in must not forget it (`LIBRARY_FORGET_MS`).
                if let Ok(store) = lock_data(&self.data).store() {
                    remember_library(store, &dirs, (self.clock)().timestamp_millis());
                }
                return false;
            }
            for lib in &dirs {
                if let Err(e) = std::fs::create_dir_all(lib) {
                    eprintln!("dhruva: cannot make {}: {e}", lib.display());
                }
            }
            *self.library.write().unwrap_or_else(|e| e.into_inner()) = dirs.clone();
            let mut data = lock_data(&self.data);
            let out = match data.store() {
                Ok(store) => Some(remember_library(
                    store,
                    &dirs,
                    (self.clock)().timestamp_millis(),
                )),
                // Not open yet: `install_main` remembers the list later.
                Err(_) => None,
            };
            let mut c = lock(&self.charts);
            c.library = dirs.clone();
            if let Some(out) = out {
                c.library_out = out;
            }
            c.dirs = with_library(without_library(&c.dirs, &old), &dirs);
        }
        if rescan {
            self.rescan_library();
        }
        true
    }

    /// Name `folder`, a finished download's, unless it has a name already.
    pub(crate) fn name_new_folder(&self, folder: &Path, name: &str) -> Result<()> {
        let folder = normalise(folder);
        // `data` before `charts`, as every setter.
        let mut data = lock_data(&self.data);
        let mut names = lock(&self.charts).folder_names.clone();
        if names.contains_key(&folder) {
            return Ok(());
        }
        names.insert(folder, name.to_string());
        self.save_folder_names(&mut data, names)
    }

    /// Save the folders' names, then use them. Nothing changes when the
    /// save fails.
    fn save_folder_names(
        &self,
        data: &mut DataSlot,
        names: HashMap<PathBuf, String>,
    ) -> Result<()> {
        let sorted: std::collections::BTreeMap<&PathBuf, &String> = names.iter().collect();
        let json = serde_json::to_string(&sorted).map_err(|e| EngineError::Store(e.to_string()))?;
        data.store()?.set_setting(KEY_FOLDER_NAMES, &json)?;
        let mut c = lock(&self.charts);
        c.folder_names = names;
        c.name_auto_groups();
        Ok(())
    }

    /// Scan the folders again (with the library) and send `ChartsChanged`.
    pub(crate) fn rescan_library(&self) {
        let dirs = lock(&self.charts).dirs.clone();
        self.set_chart_dirs(dirs, false, false);
    }

    /// `Engine::set_chart_dirs`. With `save` off the folders are not saved
    /// (they came from the saved setting).
    /// `rebuild`: ignore the saved chart list and open every chart.
    fn set_chart_dirs(
        &self,
        dirs: Vec<PathBuf>,
        save: bool,
        rebuild: bool,
    ) -> Vec<(PathBuf, String)> {
        let _rescan = lock(&self.rescan);
        let mut errors = Vec::new();
        // `rescan` is held, so the list cannot change until this scan ends.
        let library = self.library_dirs();
        // The library folders are always scanned and never saved.
        let saved_dirs = without_library(&dirs, &library);
        let dirs = with_library(dirs, &library);
        let saved = if save {
            serde_json::to_string(&saved_dirs)
                .map_err(|e| EngineError::Store(e.to_string()))
                .and_then(|json| {
                    lock_data(&self.data)
                        .store()?
                        .set_setting(KEY_CHART_DIRS, &json)
                })
        } else {
            Ok(())
        };
        if let Err(e) = saved {
            errors.push((
                self.db_path.clone(),
                format!("could not save chart folders: {e}"),
            ));
        }
        let rebuilt;
        let options = if rebuild {
            // Prepared cells trust size and time as the list does: make
            // them again too. `rescan` is held, so no scan is writing them.
            prune_prepared(&self.scan_options.prepared_dir, &[]);
            rebuilt = ScanOptions {
                rebuild_list: true,
                ..self.scan_options.clone()
            };
            &rebuilt
        } else {
            &self.scan_options
        };
        let (limited, library_out) = {
            let c = lock(&self.charts);
            (c.storage_limited, c.library_out.clone())
        };
        let mut scanned = scan_library(&dirs, &library, limited, options, &self.builtin_dir);
        add_library_out(&mut scanned, &library_out);
        errors.extend(scanned.errors.iter().cloned());
        self.apply_cm93_offsets(&scanned.catalog);
        let (failed, cm93) = lock(&self.charts).draw_errors();
        let drawn = recheck(failed, cm93, &scanned.catalog);
        errors.extend(drawn.lines());
        let pause = lock(&self.install_pause).clone();
        // The install holds `charts` only: it is slow, and `core` serves
        // the anchor tick and `push_fix`.
        {
            let mut c = lock(&self.charts);
            c.scanned_dirs = dirs.clone();
            c.dirs = dirs;
            c.install(
                scanned.catalog.clone(),
                scanned.errors,
                drawn,
                pause.as_deref(),
            );
        }
        let renderer = {
            // `data` first, then `charts`: settling may save the group.
            let mut data = lock_data(&self.data);
            let mut c = lock(&self.charts);
            match data.store() {
                Ok(store) => {
                    errors.extend(c.settle_after_install(
                        &scanned.unreadable,
                        store,
                        &self.db_path,
                    ));
                    errors.extend(c.tidy_after_scan(store, &self.db_path));
                }
                Err(e) => {
                    // As the first scan reports it.
                    let line = (self.db_path.clone(), e.to_string());
                    c.errors.push(line.clone());
                    errors.push(line);
                }
            }
            c.renderer.clone()
        };
        // `rescan` is still held: no other scan is writing cells meanwhile.
        prune(&scanned.catalog, scanned.complete, &self.scan_options);
        warm(renderer);
        self.emit(EngineEvent::ChartsChanged);
        errors
    }

    /// The variation at `fix`, worked out without holding `core` (it is
    /// taken only for a moment to read the date and the source).
    fn variation_for_fix(&self, fix: &PositionFix, now: DateTime<Utc>) -> Option<Variation> {
        finite_pos(fix.pos).then(|| {
            let device_time = (fix.source == FixSource::Device).then_some(fix.time);
            self.variation_at(fix.pos, now, device_time)
        })
    }

    /// `device_time`: the GPS date to use; `None` reads the latest device fix.
    fn variation_at(
        &self,
        at: LatLon,
        now: DateTime<Utc>,
        device_time: Option<DateTime<Utc>>,
    ) -> Variation {
        let (source, last) = {
            let core = lock_core(&self.core);
            (
                core.variation_source,
                core.last_device_fix.as_ref().map(|(f, _)| f.time),
            )
        };
        let model = self
            .model
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .model
            .clone();
        variation::compute(&model, source, at, now, device_time.or(last))
    }

    /// One tick, in stages. Each stage runs on its own under
    /// `catch_unwind`, so a panic in one cannot skip another: the GpsLost
    /// alarms depend on them. A panic while holding `core` poisons it; every
    /// later `lock` recovers it with `into_inner`, so later ticks go on.
    fn tick(&self) {
        let now = (self.clock)();
        self.run_stage("simulator", || self.tick_simulator(now));
        self.run_stage("anchor", || self.tick_anchor(now));
        self.run_stage("mob", || self.tick_mob(now));
        // Last: it can hold up no alarm.
        self.run_stage("position", || self.tick_position(now));
    }

    fn run_stage(&self, name: &str, f: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(f)).is_err() {
            eprintln!("dhruva: engine tick stage '{name}' panicked");
        }
    }

    /// Panic once if the test hook asks for `stage`.
    fn maybe_inject_panic(&self, stage: TickStage) {
        let hit = {
            let mut p = lock(&self.tick_panic);
            let hit = *p == Some(stage);
            if hit {
                *p = None;
            }
            hit
        };
        if hit {
            // No panic hook output: this is a test hook.
            std::panic::resume_unwind(Box::new("injected tick panic"));
        }
    }

    fn tick_simulator(&self, now: DateTime<Utc>) {
        // The variation is worked out before `core` is taken for the tick.
        let sim_fix = lock_core(&self.core).sim.as_ref().map(|s| s.fix_at(now));
        let sim_var = sim_fix
            .as_ref()
            .and_then(|f| self.variation_for_fix(f, now).map(|v| (f.pos, v)));
        let mut core = lock_core(&self.core);
        core.rebase(now);
        if let Some(fix) = core.sim.as_ref().map(|s| s.fix_at(now)) {
            // The simulator may have been changed in between: then the
            // value is for another place and is left out.
            let var = sim_var.filter(|(p, _)| *p == fix.pos).map(|(_, v)| v);
            self.handle_fix(&mut core, fix, now, var);
        }
    }

    fn tick_anchor(&self, now: DateTime<Utc>) {
        let mut core = lock_core(&self.core);
        self.maybe_inject_panic(TickStage::Anchor);
        core.rebase(now);
        core.anchor.on_tick(now);
        self.send_anchor(&mut core, false);
    }

    fn tick_mob(&self, now: DateTime<Utc>) {
        self.refresh_mob_var(now);
        let mut core = lock_core(&self.core);
        self.maybe_inject_panic(TickStage::Mob);
        core.rebase(now);
        core.mob.on_tick(now);
        core.mob_tick_seq = core.mob_tick_seq.wrapping_add(1);
        // The event comes first, every tick while active (for the elapsed
        // time), before any store write.
        let force = core.mob.is_active();
        self.send_mob(&mut core, now, force);
        let retry_due = (core.mob_save_error.is_some()
            || (core.mob_state_lost && !core.mob_unreadable_copied))
            && core.mob_next_save_retry.is_none_or(|t| now >= t);
        // A busy file makes a write wait (250 ms) with `core` held: one
        // tick tries it once. If the MOB save failed, the follow retry
        // waits for the next tick (its retry time is still due then).
        let mut file_busy = false;
        if retry_due {
            file_busy = self.save_mob(&mut core, now);
            self.send_mob(&mut core, now, false);
        }
        if !file_busy && core.follow_dirty && core.follow_next_retry.is_none_or(|t| now >= t) {
            reconcile_follow(&mut core, now);
            file_busy = true;
        }
        track_gone(&mut core, &self.tracks, now);
        // A failed MOB save carries the track with it on its retry.
        if !file_busy
            && core.mob_save_error.is_none()
            && core.mob_track_next_retry.is_none_or(|t| now >= t)
        {
            self.save_mob_track(&mut core, now);
        }
        self.send_gps_request(&mut core);
    }

    fn tick_position(&self, now: DateTime<Utc>) {
        let mut core = lock_core(&self.core);
        self.maybe_inject_panic(TickStage::Position);
        if core.position_is_old(now) && !core.position_old_sent {
            core.position_old_sent = true;
            self.emit(EngineEvent::PositionOld);
        }
        self.note_missing(&mut core);
        if core.position_is_missing(now) && !core.missing_sent {
            core.missing_sent = true;
            self.emit(EngineEvent::PositionOld);
        }
    }

    /// Start or end the wait for a position that is needed and not there.
    /// Called wherever following, the MOB or the displayed fix may have
    /// changed (every such path sends the GPS request, bar the simulator's
    /// stop and a fix).
    fn note_missing(&self, core: &mut Core) {
        let needed = core.follower.is_some() || core.mob.is_active();
        if !needed || core.last_fix.is_some() {
            core.missing_since = None;
            core.missing_sent = false;
        } else if core.missing_since.is_none() {
            let now = (self.clock)();
            core.rebase(now);
            core.missing_since = Some(now);
        }
    }

    fn handle_fix(
        &self,
        core: &mut Core,
        fix: PositionFix,
        now: DateTime<Utc>,
        var: Option<Variation>,
    ) {
        core.rebase(now);
        let simulated = fix.source == FixSource::Simulator;
        // Smoothed motion, before the MOB path so `mob_view` sees it. Only
        // for a fix that will be displayed.
        let shown = if core.sim.is_some() == simulated {
            Some(core.motion.update(&fix))
        } else {
            None
        };
        if !simulated {
            core.sim_latched_out = true;
            core.device_since_sim_start = true;
            core.last_device_fix = Some((fix.clone(), now));
            core.fix_meter.on_fix(now);
        }

        // Anchor path: see the module docs.
        let to_anchor = !simulated || !core.sim_latched_out;
        if to_anchor && core.anchor_allowed && core.boat_gps == Some(true) {
            core.anchor.on_fix(&fix, now);
            self.send_anchor(core, false);
        }

        // MOB path: not gated on Boat GPS. A device fix latches simulator
        // fixes out for as long as the MOB lasts.
        let mob_active = core.mob.is_active();
        if mob_active {
            if !simulated {
                core.mob_sim_latched_out = true;
            }
            if !simulated || !core.mob_sim_latched_out {
                let pending_before = core.mob.pending_count();
                core.mob.on_fix(&fix, now);
                let filled = core.mob.pending_count() != pending_before;
                if filled {
                    core.mob_gen += 1;
                }
                let usable = usable_for_nav(&fix);
                if usable && let Some(v) = var.clone() {
                    core.mob_var = Some((fix.pos, v));
                }
                // The event first, then the store writes.
                self.send_mob(core, now, false);
                // A pending mark was filled: save it (only then).
                if filled {
                    self.save_mob(core, now);
                    self.send_mob(core, now, false);
                }
                if usable {
                    record_track_point(core, &self.tracks, &fix, now);
                }
            }
        }

        // Display and navigation: simulator fixes only while it runs.
        let Some(shown) = shown else {
            return;
        };
        core.last_fix = Some(fix.clone());
        core.last_fix_at = Some(now);
        core.position_old_sent = false;
        self.note_missing(core);
        self.emit(EngineEvent::Fix {
            fix: fix.clone(),
            var: var.clone(),
            shown,
        });

        // During a MOB the follower is suspended and the track takes the
        // MOB path's fixes only.
        if mob_active || !usable_for_nav(&fix) {
            return;
        }
        self.follow_fix(core, &fix, shown.sog_kn, var, now);
        save_follow(core, now);
        record_track_point(core, &self.tracks, &fix, now);
    }

    /// Give `fix` to the route follower, if any, and send what it says.
    /// The caller saves the progress (`save_follow`).
    fn follow_fix(
        &self,
        core: &mut Core,
        fix: &PositionFix,
        eta_sog_kn: Option<f64>,
        var: Option<Variation>,
        now: DateTime<Utc>,
    ) {
        let Some(f) = core.follower.as_mut() else {
            return;
        };
        let mut st = f.update(fix, eta_sog_kn);
        st.var = var;
        if st.finished {
            // Arrived at the last point: following ends here, in memory
            // and in the safety file, so a restart does not bring the
            // route back (issue #142). The arrival is sent once.
            core.follow_touched = true;
            core.follower = None;
            core.follow_status = None;
            core.follow_note = None;
            core.follow_last = None;
            reconcile_follow(core, now);
        } else {
            core.follow_status = Some(st.clone());
        }
        self.emit(EngineEvent::Follow(Some(st)));
        self.send_gps_request(core);
    }

    /// Write `mob_track` to the safety file if it is not there. A failure
    /// is only logged: it never touches the MOB or its `save_error`.
    fn save_mob_track(&self, core: &mut Core, now: DateTime<Utc>) {
        if !core.mob_track_dirty || !core.safety.is_open() {
            return;
        }
        let Some(json) = core.mob_track.as_ref().and_then(MobTrack::json) else {
            core.mob_track_dirty = false;
            return;
        };
        match core.safety.set(KEY_MOB_TRACK, &json) {
            Ok(()) => {
                core.mob_track_dirty = false;
                core.mob_track_next_retry = None;
            }
            Err(e) => {
                if core.mob_track_next_retry.is_none() {
                    eprintln!("dhruva: could not save the MOB track (will retry): {e}");
                }
                core.mob_track_next_retry = Some(now + MOB_SAVE_RETRY);
            }
        }
    }

    /// Write the MOB keys in `set`, with the track in the same write if it
    /// is due. The track never fails the MOB: if the joint write is refused,
    /// the MOB keys are written alone (not after a busy file, which was
    /// waited on already).
    fn write_with_track(
        &self,
        core: &mut Core,
        set: &[(&str, &str)],
        now: DateTime<Utc>,
    ) -> Result<()> {
        let track = core
            .mob_track_dirty
            .then(|| core.mob_track.as_ref().and_then(MobTrack::json))
            .flatten();
        let Some(track) = track else {
            return core.safety.write(set, &[]);
        };
        let mut both = set.to_vec();
        both.push((KEY_MOB_TRACK, track.as_str()));
        let Err(e) = core.safety.write(&both, &[]) else {
            core.mob_track_dirty = false;
            core.mob_track_next_retry = None;
            return Ok(());
        };
        if core.mob_track_next_retry.is_none() {
            eprintln!("dhruva: could not save the MOB track (will retry): {e}");
        }
        core.mob_track_next_retry = Some(now + MOB_SAVE_RETRY);
        if file_busy(&e) {
            return Err(e);
        }
        core.safety.write(set, &[])
    }

    /// Whether the stopped man overboard track `id` is saved. Waits up to
    /// [`TRACK_READ_WAIT`] for its points; `core` is not held.
    fn stopped_track(&self, id: Uuid) -> MobClearTrack {
        if !self.tracks.flush(TRACK_READ_WAIT) {
            return MobClearTrack::NotYet;
        }
        match self.aux.get().and_then(|s| s.newest_track_points(id, 1)) {
            Ok(points) if points.is_empty() => MobClearTrack::None,
            Ok(_) => MobClearTrack::Saved,
            Err(e) => {
                eprintln!("dhruva: could not read the MOB track: {e}");
                MobClearTrack::NotYet
            }
        }
    }

    /// The MOB is active and was restored: go on with the track `stored` in
    /// the safety file, or keep what the person did in this run, or start a
    /// man overboard track.
    fn take_up_mob_track(&self, core: &mut Core, stored: Option<MobTrack>, now: DateTime<Utc>) {
        let recording = core.recording.as_ref().map(|r| r.id);
        // A man overboard track this run started, before the file was read.
        let temp = core
            .mob_track
            .clone()
            .filter(|t| t.ours && !t.ended && Some(t.id) == recording);
        match stored {
            Some(mut t) if !t.ended => {
                if !core.track_touched {
                    let mut displaced = recording;
                    // The Start or Resume below takes over from it in
                    // one write: no stop first.
                    if let Some(temp) = temp.filter(|x| x.id != t.id) {
                        displaced = temp.resume;
                    }
                    if t.ours && t.resume.is_none() {
                        t.resume = displaced;
                    }
                    t.resume = t.resume.filter(|r| *r != t.id);
                    if recording == Some(t.id) {
                        set_mob_track(core, t);
                    } else {
                        self.tracks.push(if t.ours {
                            TrackOp::Start {
                                id: t.id,
                                name: t.name.clone(),
                                started: t.started,
                            }
                        } else {
                            TrackOp::Resume(t.id)
                        });
                        core.recording = Some(Recording {
                            id: t.id,
                            last: None,
                        });
                        core.mob_track_seq += 1;
                        set_mob_track(core, t);
                    }
                }
            }
            Some(t) => {
                remember_ended_mob_track(core, &t);
                if recording == Some(t.id) {
                    core.recording = None;
                    if let Some(id) = t.resume {
                        self.tracks.push(TrackOp::Resume(id));
                        core.recording = Some(Recording { id, last: None });
                    } else {
                        self.tracks.push(TrackOp::StopIf(t.id));
                    }
                }
            }
            None => {}
        }
        // Stopped by the person in this run: theirs stands.
        if !(core.track_touched && core.mob_track.as_ref().is_some_and(|t| t.ended)) {
            start_mob_track(core, &self.tracks, now);
        }
    }

    /// Main has opened and names `id` as the recording track.
    fn take_up_main_recording(&self, core: &mut Core, id: Uuid, now: DateTime<Utc>) {
        let recording = core.recording.as_ref().map(|r| r.id);
        let ours = core
            .mob_track
            .as_ref()
            .is_some_and(|t| t.ours && !t.ended && Some(t.id) == recording);
        if let Some((_, resume)) = ended_mob_track(core).filter(|(ended, _)| *ended == id) {
            let Some(resume) = resume else {
                self.tracks.push(TrackOp::StopIf(id));
                return;
            };
            if recording.is_none() {
                self.tracks.push(TrackOp::Resume(resume));
                core.recording = Some(Recording {
                    id: resume,
                    last: None,
                });
            } else {
                self.tracks.push(TrackOp::StopIf(id));
                if ours
                    && let Some(t) = core.mob_track.as_mut()
                    && t.resume.is_none()
                {
                    t.resume = Some(resume);
                    core.mob_track_dirty = true;
                }
            }
        } else if recording == Some(id) {
            return;
        } else if recording.is_none() {
            core.recording = Some(Recording { id, last: None });
            if core.mob_track_seq > 0 {
                // A MOB track was queued before main opened and has been
                // stopped since: the queue is about to clear or overwrite
                // this setting, so it is set again after.
                self.tracks.push(TrackOp::Resume(id));
            }
            start_mob_track(core, &self.tracks, now);
        } else if ours && let Some(t) = core.mob_track.as_mut() {
            t.resume = Some(id);
            core.mob_track_dirty = true;
        }
        self.save_mob_track(core, now);
    }

    /// Stop the man overboard track, if it is the one recording, and record
    /// again what it displaced.
    fn end_mob_track(&self, core: &mut Core) {
        let Some(t) = core.mob_track.as_mut() else {
            return;
        };
        if !t.ours || t.ended || core.recording.as_ref().map(|r| r.id) != Some(t.id) {
            return;
        }
        t.ended = true;
        let (id, resume) = (t.id, t.resume);
        core.recording = None;
        // One op either way: a stop and then a resume could be written apart,
        // and a kill between them would leave nothing recording.
        if let Some(id) = resume {
            core.recording = Some(Recording { id, last: None });
            self.tracks.push(TrackOp::Resume(id));
        } else {
            self.tracks.push(TrackOp::StopIf(id));
        }
        self.send_gps_request(core);
    }

    /// Save the MOB (the `mob` key of the safety file) with a short wait for
    /// a busy file.
    /// A failure sets `save_error` (when there is a mark to lose) and the
    /// time of the next retry by the tick; a success clears the error.
    /// Returns true when a write failed.
    ///
    /// While the `mob` key still holds an unreadable JSON, it is never
    /// replaced before a copy of it exists. With a copy, a save with no mark
    /// writes nothing (a restart then sounds StateLost again); with at least
    /// one mark it saves normally, and a later restart restores that MOB.
    /// The caller sends the state afterwards.
    fn save_mob(&self, core: &mut Core, now: DateTime<Utc>) -> bool {
        if !core.mob.is_active() {
            return false;
        }
        let has_marks = core.mob.has_marks();
        // The unreadable copy's write already saved the new MOB.
        let mut saved_with_copy = false;
        if core.mob_state_lost
            && !core.mob_unreadable_copied
            && let Some(json) = core.mob_unreadable_json.clone()
        {
            // With a mark to save, the copy and the new MOB go in one
            // transaction: both land or neither does.
            let new_json = has_marks
                .then(|| {
                    serde_json::to_string(&core.mob.saved())
                        .map_err(|e| EngineError::Store(format!("cannot write the MOB state: {e}")))
                })
                .transpose();
            let copy = new_json.and_then(|new_json| {
                let key = unreadable_key(core, &json)?;
                match &new_json {
                    Some(j) => self.write_with_track(
                        core,
                        &[(key.as_str(), json.as_str()), (KEY_MOB, j.as_str())],
                        now,
                    )?,
                    None => core.safety.set(&key, &json)?,
                }
                Ok((key, new_json.is_some()))
            });
            match copy {
                Ok((key, with_mob)) => {
                    core.mob_unreadable_copied = true;
                    core.mob_restore_error = Some(state_lost_text(&key));
                    saved_with_copy = with_mob;
                }
                Err(e) => {
                    // `mob` holds the only copy: do not touch it.
                    core.mob_next_save_retry = Some(now + MOB_SAVE_RETRY);
                    if has_marks {
                        if core.mob_save_error.is_none() {
                            eprintln!(
                                "dhruva: could not keep the unreadable MOB (will retry): {e}"
                            );
                        }
                        core.mob_save_error =
                            Some(format!("the unreadable MOB copy could not be kept ({e})"));
                    }
                    return true;
                }
            }
        }
        if core.mob_state_lost && !has_marks {
            core.mob_save_error = None;
            core.mob_next_save_retry = None;
            self.save_mob_track(core, now);
            return false;
        }
        let result = if saved_with_copy {
            Ok(())
        } else {
            serde_json::to_string(&core.mob.saved())
                .map_err(|e| EngineError::Store(format!("cannot write the MOB state: {e}")))
                .and_then(|j| self.write_with_track(core, &[(KEY_MOB, j.as_str())], now))
        };
        if let Err(e) = result {
            if core.mob_save_error.is_none() {
                eprintln!("dhruva: could not save the MOB (will retry): {e}");
            }
            core.mob_save_error = Some(e.to_string());
            core.mob_next_save_retry = Some(now + MOB_SAVE_RETRY);
            return true;
        }
        core.mob_state_lost = false;
        // Saved. A backup file this MOB was restored from is older than
        // this state: it must go, or the next start would restore it.
        if core.mob_sidecar_pending {
            match mob_sidecar::remove(&core.mob_sidecar) {
                Ok(()) => core.mob_sidecar_pending = false,
                Err(e) => {
                    let msg = format!("the old MOB backup file could not be removed: {e}");
                    if core.mob_save_error.is_none() {
                        eprintln!("dhruva: {msg} (will retry)");
                    }
                    core.mob_save_error = Some(msg);
                    core.mob_next_save_retry = Some(now + MOB_SAVE_RETRY);
                    return true;
                }
            }
        }
        core.mob_save_error = None;
        core.mob_next_save_retry = None;
        false
    }

    /// First step of `clear_mob`, under `core`: the waypoints for the marks,
    /// the report, the unreadable copy still due, and `mob_gen`. `None` when
    /// no MOB is active. A MOB restored from the old backup file is saved to
    /// the safety file first: the file is only removed once the safety file
    /// has that MOB, or a kill after a failed clear would bring back an
    /// older MOB (or none).
    fn plan_clear(
        &self,
        core: &mut Core,
        now: DateTime<Utc>,
        utc_offset_min: i32,
    ) -> Result<Option<ClearPlan>> {
        let MobState::Active(active) = core.mob.state() else {
            return Ok(None);
        };
        let mut report = MobClearReport::default();
        let mut waypoints = Vec::new();
        for m in &active.marks {
            let (pos, note) = match (m.pos, &m.last_known) {
                (Some(pos), _) => (pos, None),
                (None, Some(lk)) => {
                    // Whole minutes between the last fix and the press, both
                    // on the receive clock.
                    let mins = (m.pressed_at - lk.received_at).num_minutes().max(0);
                    (
                        lk.pos,
                        Some(format!(
                            "MOB position never fixed; last known position, {mins} min old"
                        )),
                    )
                }
                (None, None) => {
                    report.skipped.push(m.number);
                    continue;
                }
            };
            report.saved.push(m.id);
            waypoints.push(Waypoint {
                id: m.id,
                name: mob_mark_name(m.number, m.pressed_at, utc_offset_min),
                pos,
                sym: Some("mob".into()),
                note,
                created: Some(m.pressed_at),
                eta: None,
            });
        }
        // With no copy of an unreadable MOB yet, it goes in with the clear.
        let extra = match (core.mob_unreadable_json.clone(), core.mob_state_lost) {
            (Some(json), true) if !core.mob_unreadable_copied => {
                // No key can be found: the clear fails and changes nothing.
                let key = unreadable_key(core, &json)?;
                Some((key, json))
            }
            _ => None,
        };
        if core.mob_sidecar_pending && self.save_mob(core, now) {
            let why = core.mob_save_error.clone().unwrap_or_default();
            return Err(EngineError::Store(format!(
                "the MOB is not saved yet ({why})"
            )));
        }
        Ok(Some(ClearPlan {
            seen_gen: core.mob_gen,
            mark_ids: active.marks.iter().map(|m| m.id).collect(),
            waypoints,
            report,
            extra,
        }))
    }

    /// The user changed the MOB: send it, save it straight away, and send it
    /// again if the save changed what the app shows.
    fn mob_changed(&self, core: &mut Core, now: DateTime<Utc>) {
        self.send_mob(core, now, false);
        self.save_mob(core, now);
        self.send_mob(core, now, false);
    }

    /// Work out the variation at the boat's MOB position (without holding
    /// `core` while the model is read) and keep it for `mob_view`.
    fn refresh_mob_var(&self, now: DateTime<Utc>) {
        let boat = match lock_core(&self.core).mob.state() {
            MobState::Active(a) => a.guidance.map(|g| g.boat),
            MobState::Inactive => None,
        };
        if let Some(boat) = boat {
            let v = self.variation_at(boat, now, None);
            lock_core(&self.core).mob_var = Some((boat, v));
        }
    }

    /// The MOB state as the app sees it: the watch's state with what the
    /// engine knows added (variation at the boat, simulator note, the
    /// suspended route).
    fn mob_view(&self, core: &Core, now: DateTime<Utc>) -> MobState {
        let mut st = core.mob.state();
        if let MobState::Active(a) = &mut st {
            if let (Some(g), Some((at, v))) = (a.guidance.as_mut(), &core.mob_var)
                && *at == g.boat
            {
                g.bearing_mag_deg = v.to_magnetic(g.bearing_deg);
                g.var = Some(v.clone());
            }
            // Speed and course over ground are the smoothed ones, when the
            // guidance comes from the fix on display. Boat, distance and
            // bearing stay raw.
            if let Some(g) = a.guidance.as_mut()
                && core.last_fix.as_ref().is_some_and(|f| f.source == g.source)
            {
                let m = core.motion.current();
                g.cog_deg = m.cog_deg;
                g.sog_kn = m.sog_kn;
            }
            a.simulator_note = core.sim.is_some()
                && core
                    .last_device_fix
                    .as_ref()
                    .is_some_and(|(_, received_at)| now - *received_at <= MOB_FIX_MAX_AGE);
            a.suspended_route = core.suspended.as_ref().map(|f| f.route_name().to_string());
            a.save_error = core.mob_save_error.clone();
            a.restored = core.mob_restored;
            a.tick_seq = core.mob_tick_seq;
        }
        st
    }

    /// Send the MOB state if it, or its restore error, changed since the
    /// last event (or always when `force`).
    fn send_mob(&self, core: &mut Core, now: DateTime<Utc>, force: bool) {
        let st = self.mob_view(core, now);
        let error_changed = core.mob_restore_error != core.mob_restore_sent;
        if force || error_changed || st != core.mob_sent {
            core.mob_restore_sent = core.mob_restore_error.clone();
            core.mob_sent = st.clone();
            self.emit(EngineEvent::Mob(st));
        }
        self.send_gps_request(core);
    }

    /// The GPS request for the current state.
    fn gps_request_of(&self, core: &Core) -> GpsRequest {
        gps_request(
            core.app_visible,
            core.mob.is_active(),
            core.anchor.state() != AnchorState::Disarmed,
            core.recording.is_some(),
            core.follower.is_some(),
        )
    }

    /// Send the GPS request if it differs from the last one sent.
    fn send_gps_request(&self, core: &mut Core) {
        self.note_missing(core);
        let req = self.gps_request_of(core);
        if core.gps_sent != Some(req) {
            core.gps_sent = Some(req);
            self.emit(EngineEvent::GpsRequest(req));
        }
    }

    /// Send the anchor state if it, or its restore error, changed since
    /// the last event (or always when `force`).
    fn send_anchor(&self, core: &mut Core, force: bool) {
        let st = core.anchor.state();
        let error_changed = core.anchor_restore_error != core.anchor_restore_sent;
        if force || error_changed || st != core.anchor_sent {
            core.anchor_restore_sent = core.anchor_restore_error.clone();
            core.anchor_sent = st.clone();
            self.emit(EngineEvent::Anchor(st));
        }
        self.send_gps_request(core);
    }

    pub(crate) fn emit(&self, ev: EngineEvent) {
        lock(&self.subscribers).retain(|s| s.send(ev.clone()).is_ok());
    }

    /// The offsets saved for the CM93 set `set_id`, exactly: a store error
    /// or a value that is not readable is an error (a save must never
    /// overwrite what it could not read). Non-finite numbers are dropped
    /// and the rest clamped.
    fn load_cm93_offsets(store: &Store, set_id: &str) -> Result<HashMap<String, (f64, f64)>> {
        let key = format!("{KEY_CM93_OFFSETS}{set_id}");
        let Some(json) = store.get_setting(&key)? else {
            return Ok(HashMap::new());
        };
        let m = serde_json::from_str::<HashMap<String, [f64; 2]>>(&json).map_err(|e| {
            EngineError::Store(format!(
                "the saved CM93 offsets of {set_id} cannot be read ({e}); nothing was changed"
            ))
        })?;
        let clamp = |v: f64| v.clamp(-CM93_OFFSET_MAX_M, CM93_OFFSET_MAX_M);
        Ok(m.into_iter()
            .filter(|(_, v)| v[0].is_finite() && v[1].is_finite())
            .map(|(k, v)| (k, (clamp(v[0]), clamp(v[1]))))
            .collect())
    }

    /// [`Inner::load_cm93_offsets`] for drawing: what cannot be read counts
    /// as no offsets (and is logged), so the chart still draws.
    fn read_cm93_offsets(data: &mut DataSlot, set_id: &str) -> HashMap<String, (f64, f64)> {
        data.store()
            .and_then(|s| Self::load_cm93_offsets(s, set_id))
            .unwrap_or_else(|e| {
                eprintln!("dhruva: CM93 offsets of {set_id} not used: {e}");
                HashMap::new()
            })
    }

    /// Give every CM93 set of `catalog` its saved offsets. Done before a
    /// catalog is installed, so no tile is drawn from it (and cached) with
    /// zero offsets. Takes the store lock only.
    fn apply_cm93_offsets(&self, catalog: &Catalog) {
        for s in catalog.cm93_sets() {
            if let Some(set) = s.as_cm93() {
                let offsets = Self::read_cm93_offsets(&mut lock_data(&self.data), set.set_id());
                set.set_offsets(offsets);
            }
        }
    }

    /// The renderer and the catalog it draws, taken together.
    fn renderer_and_catalog(&self) -> (Arc<TileRenderer>, Arc<Catalog>) {
        let c = lock(&self.charts);
        (c.renderer.clone(), c.catalog.clone())
    }

    /// Report the charts of `catalog` (from the saved list) that failed to
    /// open while drawing, if it is still the chart set: named in the chart
    /// errors and left out (`ChartsChanged` is sent).
    fn note_open_failures(&self, catalog: &Arc<Catalog>) {
        if !catalog.has_open_failures() {
            return;
        }
        let failed = catalog.take_open_failures();
        let new = {
            let mut c = lock(&self.charts);
            Arc::ptr_eq(&c.catalog, catalog)
                && failed
                    .into_iter()
                    .fold(false, |new, (path, why)| c.chart_failed(&path, why) | new)
        };
        if new {
            self.emit(EngineEvent::ChartsChanged);
        }
    }

    /// The CM93 set (of the installed catalog) an area key belongs to: the
    /// one whose id the key starts with, before `|`.
    fn cm93_set_of_key(&self, area_key: &str) -> Option<Arc<dyn ChartSource>> {
        let catalog = lock(&self.charts).catalog.clone();
        catalog.cm93_sets().into_iter().find(|s| {
            s.as_cm93().is_some_and(|c| {
                area_key
                    .strip_prefix(c.set_id())
                    .is_some_and(|rest| rest.starts_with('|'))
            })
        })
    }
}

fn valid_pos(p: LatLon) -> bool {
    finite_pos(p) && p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0
}

/// Is the saved MOB one that `MobWatch::restore` can use safely? Anything
/// else is treated as unreadable.
fn saved_mob_is_usable(s: &SavedMob) -> bool {
    let ids: HashSet<Uuid> = s.marks.iter().map(|m| m.id).collect();
    s.version == 1
        && !s.marks.is_empty()
        && ids.len() == s.marks.len()
        && s.target.is_none_or(|t| ids.contains(&t))
        && s.marks.iter().all(|m| {
            m.pos.is_none_or(valid_pos)
                && m.history.iter().all(|p| valid_pos(*p))
                && m.last_known.as_ref().is_none_or(|lk| valid_pos(lk.pos))
        })
}

/// What `open` found for the MOB.
struct MobRestore {
    watch: MobWatch,
    restored: bool,
    state_lost: bool,
    error: Option<String>,
    /// The unreadable JSON, while the `mob` key still holds it.
    junk: Option<String>,
    /// The setting that holds its copy; `None` when no key could be found.
    copy_key: Option<String>,
    copied: bool,
    /// The MOB came from the old backup file, which the safety file may not hold.
    from_sidecar: bool,
}

/// Where a copy of unreadable JSON `json` goes: `mob_unreadable`, unless it
/// holds something else (that is never overwritten), then the first free
/// `mob_unreadable_N` (N up to 99). The bool is true when the copy is
/// already there.
fn find_unreadable_key(
    get: impl Fn(&str) -> Result<Option<String>>,
    json: &str,
) -> Result<(String, bool)> {
    let candidates = std::iter::once(KEY_MOB_UNREADABLE.to_string())
        .chain((2..=99).map(|n| format!("{KEY_MOB_UNREADABLE}_{n}")));
    for key in candidates {
        match get(&key)? {
            None => return Ok((key, false)),
            Some(old) if old == json => return Ok((key, true)),
            Some(_) => {}
        }
    }
    Err(EngineError::Store("too many unreadable MOB copies".into()))
}

/// The key for the copy of `json`, found now if the search at open failed.
/// Once chosen it is kept, also when the write to it fails.
fn unreadable_key(core: &mut Core, json: &str) -> Result<String> {
    if let Some(k) = &core.mob_unreadable_key {
        return Ok(k.clone());
    }
    let (key, _) = find_unreadable_key(|k| core.safety.get(k), json)?;
    core.mob_unreadable_key = Some(key.clone());
    Ok(key)
}

/// What the app shows while the saved MOB is lost and its copy is safe.
fn state_lost_text(key: &str) -> String {
    if key == KEY_MOB_UNREADABLE {
        return MOB_STATE_LOST_TEXT.to_string();
    }
    format!(
        "{MOB_STATE_LOST_TEXT} (an older copy in {KEY_MOB_UNREADABLE} was not overwritten; this one is in {key})"
    )
}

/// A follow write failed: the tick reconciles the file every 10 s.
fn follow_failed(core: &mut Core, now: DateTime<Utc>, what: &str, e: &EngineError) {
    if !core.follow_dirty {
        eprintln!("dhruva: {what} (will retry): {e}");
    }
    core.follow_dirty = true;
    core.follow_next_retry = Some(now + MOB_SAVE_RETRY);
}

fn follow_json(f: &RouteFollower) -> Option<String> {
    serde_json::to_string(&f.saved())
        .map_err(|e| eprintln!("dhruva: cannot save the followed route: {e}"))
        .ok()
}

/// Save the followed route's state under `core`, if it changed since the
/// last try. Only the safety file is touched. A failure is logged and the
/// file is made right again at the next change or by the tick's
/// reconcile; following goes on.
fn save_follow(core: &mut Core, now: DateTime<Utc>) {
    let Some(json) = core.follower.as_ref().and_then(follow_json) else {
        return;
    };
    if core.follow_last.as_deref() == Some(json.as_str()) {
        return;
    }
    match core.safety.set(KEY_FOLLOW, &json) {
        Ok(()) => {
            // This write is the follower's state: nothing is left to fix.
            core.follow_dirty = false;
            core.follow_next_retry = None;
        }
        Err(e) => follow_failed(core, now, "could not save the followed route", &e),
    }
    core.follow_last = Some(json);
}

/// Make the safety file match memory: `follow` from the follower (or
/// deleted), `follow_suspended` from the suspended route (or deleted), in
/// one write. On failure the tick tries again in 10 s.
fn reconcile_follow(core: &mut Core, now: DateTime<Utc>) {
    let followed = core.follower.as_ref().and_then(follow_json);
    let suspended = core.suspended.as_ref().and_then(follow_json);
    let mut set: Vec<(&str, &str)> = Vec::new();
    let mut gone: Vec<&str> = Vec::new();
    match &followed {
        Some(j) => set.push((KEY_FOLLOW, j)),
        None if core.follower.is_none() => gone.push(KEY_FOLLOW),
        None => {}
    }
    match &suspended {
        Some(j) => set.push((KEY_FOLLOW_SUSPENDED, j)),
        None if core.suspended.is_none() => gone.push(KEY_FOLLOW_SUSPENDED),
        None => {}
    }
    match core.safety.write(&set, &gone) {
        Ok(()) => {
            core.follow_dirty = false;
            core.follow_next_retry = None;
            core.follow_last = followed;
        }
        Err(e) => follow_failed(core, now, "could not save the followed route", &e),
    }
}

/// The MOB's first press: `follow` moves to `follow_suspended` in one
/// write, after the MOB itself is saved. If that fails (logged), the tick
/// tries again; a `follow` left in the file is read as suspended on the
/// next open while a MOB is saved.
fn suspend_saved_follow(core: &mut Core, now: DateTime<Utc>) {
    core.follow_last = None;
    let Some(json) = core.suspended.as_ref().and_then(follow_json) else {
        return;
    };
    if let Err(e) = core
        .safety
        .write(&[(KEY_FOLLOW_SUSPENDED, json.as_str())], &[KEY_FOLLOW])
    {
        follow_failed(core, now, "could not save the suspended route", &e);
    }
}

/// Resume after a MOB: `follow_suspended` moves back to `follow` in one
/// write. A failure is logged and tried again; following goes on.
fn resume_saved_follow(core: &mut Core, now: DateTime<Utc>) {
    core.follow_last = None;
    let Some(json) = core.follower.as_ref().and_then(follow_json) else {
        return;
    };
    match core
        .safety
        .write(&[(KEY_FOLLOW, json.as_str())], &[KEY_FOLLOW_SUSPENDED])
    {
        Ok(()) => core.follow_last = Some(json),
        Err(e) => follow_failed(core, now, "could not save the resumed route", &e),
    }
}

const FOLLOW_RESTORE_FAILED: &str = "Saved route following could not be restored";

struct FollowRestore {
    follower: Option<RouteFollower>,
    suspended: Option<RouteFollower>,
    note: Option<String>,
    last: Option<String>,
}

/// Read `follow` and `follow_suspended` on open. An unreadable value is
/// kept as it is, nothing is followed from it, and the note says so. A
/// `follow` found while a MOB is saved is the route the press suspended
/// (its move did not reach the file): it is suspended, not followed.
fn restore_follow(safety: &mut SafetyStore, mob_active: bool) -> Result<FollowRestore> {
    fn parse(key: &str, json: &str) -> Option<RouteFollower> {
        let f = serde_json::from_str::<crate::follow::SavedFollow>(json)
            .ok()
            .and_then(RouteFollower::from_saved);
        if f.is_none() {
            eprintln!("dhruva: saved {key} is unreadable and is kept as it is: {json}");
        }
        f
    }
    let mut saved_suspended = safety.get(KEY_FOLLOW_SUSPENDED)?;
    let mut saved_follow = safety.get(KEY_FOLLOW)?;
    // A finished route is not followed any more (issue #142): one saved
    // by an older version goes from the file. If that delete fails it is
    // still not followed, and the next open tries again.
    let mut finished: Vec<&str> = Vec::new();
    for (key, json) in [
        (KEY_FOLLOW_SUSPENDED, &mut saved_suspended),
        (KEY_FOLLOW, &mut saved_follow),
    ] {
        if json
            .as_deref()
            .and_then(|j| serde_json::from_str::<crate::follow::SavedFollow>(j).ok())
            .is_some_and(|f| f.finished)
        {
            *json = None;
            finished.push(key);
        }
    }
    if !finished.is_empty()
        && let Err(e) = safety.write(&[], &finished)
    {
        eprintln!("dhruva: could not forget the finished route: {e}");
    }
    let mut out = FollowRestore {
        follower: None,
        suspended: None,
        note: None,
        last: None,
    };
    let mut unreadable = false;
    if let Some(json) = saved_suspended {
        match parse(KEY_FOLLOW_SUSPENDED, &json) {
            Some(f) => out.suspended = Some(f),
            None => unreadable = true,
        }
    }
    if let Some(json) = saved_follow {
        match parse(KEY_FOLLOW, &json) {
            Some(f) if mob_active => {
                if out.suspended.is_none() && !unreadable {
                    // Finish the move the press began.
                    if let Ok(j) = serde_json::to_string(&f.saved())
                        && let Err(e) =
                            safety.write(&[(KEY_FOLLOW_SUSPENDED, j.as_str())], &[KEY_FOLLOW])
                    {
                        eprintln!("dhruva: could not move the saved route to suspended: {e}");
                    }
                    out.suspended = Some(f);
                }
            }
            Some(f) => {
                out.note = Some(restored_note(f.route_name()));
                out.last = serde_json::to_string(&f.saved()).ok();
                out.follower = Some(f);
            }
            None => unreadable = true,
        }
    }
    if unreadable {
        out.note = Some(FOLLOW_RESTORE_FAILED.to_string());
    }
    Ok(out)
}

/// The route a MOB suspended was saved in main. Other points or places:
/// the suspended copy becomes the new route, followed from its first point
/// as after any edit. Only names changed (or a position by its last digit,
/// as a copy back from JSON can): the copy takes them and keeps its
/// progress. Under `core`; a failed write is retried by the tick.
fn refresh_suspended_route(inner: &Inner, r: &Route) {
    let mut core = lock_core(&inner.core);
    let Some(f) = core.suspended.as_mut() else {
        return;
    };
    if f.route_id() != r.id || f.route() == r {
        return;
    }
    if f.same_course(r) {
        f.set_route(r.clone());
    } else {
        *f = RouteFollower::new(r.clone(), DEFAULT_ARRIVAL_RADIUS_NM);
    }
    core.follow_touched = true;
    reconcile_follow(&mut core, (inner.clock)());
    // The MOB view names the suspended route.
    let now = (inner.clock)();
    inner.send_mob(&mut core, now, false);
}

/// The followed and the suspended copy of route `id` take its new name, in
/// memory, in the safety file and where plugins and the MOB view read it.
/// Their points and progress are not touched. Under `core`; a failed write
/// is retried by the tick.
fn rename_route_copies(inner: &Inner, id: Uuid, name: &str) {
    let mut core = lock_core(&inner.core);
    let now = (inner.clock)();
    let mut note_changed = false;
    if let Some(f) = core.follower.as_mut().filter(|f| f.route_id() == id) {
        let old = f.route_name().to_string();
        f.rename(name);
        let info = active_info(f.route());
        if core.follow_note.as_deref() == Some(restored_note(&old).as_str()) {
            core.follow_note = Some(restored_note(name));
            note_changed = true;
        }
        core.follow_touched = true;
        save_follow(&mut core, now);
        inner.nav_pub.set_active(Some(info));
    }
    if let Some(f) = core.suspended.as_mut().filter(|f| f.route_id() == id) {
        f.rename(name);
        let info = active_info(f.route());
        core.follow_touched = true;
        reconcile_follow(&mut core, now);
        inner.nav_pub.set_suspended(Some(info));
        // The MOB view names the suspended route.
        inner.send_mob(&mut core, now, false);
    }
    drop(core);
    if note_changed {
        // The app reads the note again on this event.
        inner.emit(EngineEvent::DataChanged);
    }
}

/// The note on a followed route that came back after a restart.
fn restored_note(name: &str) -> String {
    format!("Following {name} (restored)")
}

/// A new name from the person: trimmed, and not blank.
fn new_name(name: &str) -> Result<&str> {
    match name.trim() {
        "" => Err(EngineError::InvalidInput("Enter a name".into())),
        name => Ok(name),
    }
}

/// After main is open: the route a MOB suspended takes the points main has
/// for it, in case it was edited during the MOB and the safety file missed
/// the change (a failed write, then a kill). Gone from main or unreadable,
/// the copy is kept.
fn check_suspended_route(inner: &Inner) {
    let Some(id) = lock_core(&inner.core)
        .suspended
        .as_ref()
        .map(RouteFollower::route_id)
    else {
        return;
    };
    let route = lock_data(&inner.data).store().and_then(|s| s.get_route(id));
    if let Ok(r) = route {
        refresh_suspended_route(inner, &r);
    }
}

/// After main is open: a followed route that is gone from main is still
/// followed from the saved copy, and the note says so. Main is read with
/// `core` not held. A read error changes nothing.
fn check_followed_route_exists(inner: &Inner) {
    check_suspended_route(inner);
    let Some(id) = lock_core(&inner.core)
        .follower
        .as_ref()
        .map(RouteFollower::route_id)
    else {
        return;
    };
    let gone = matches!(
        lock_data(&inner.data).store().and_then(|s| s.get_route(id)),
        Err(EngineError::NotFound)
    );
    if gone {
        let changed = {
            let mut core = lock_core(&inner.core);
            let note = "Route deleted; following the saved copy";
            let changed = core.follower.as_ref().is_some_and(|f| f.route_id() == id)
                && core.follow_note.as_deref().is_some_and(|n| n != note);
            if changed {
                core.follow_note = Some(note.to_string());
            }
            changed
        };
        if changed {
            // The app re-reads the note on this event; `DataStore` came
            // before the note changed.
            inner.emit(EngineEvent::DataChanged);
        }
    }
}

/// Read the saved MOB on open. An unreadable (or unusable) setting is copied
/// to `mob_unreadable` before anything else is written, and the watch then
/// sounds `StateLost`: never silence. The `mob` key itself is not
/// touched.
fn restore_mob(store: &SafetyStore, sidecar: &Path, now: DateTime<Utc>) -> Result<MobRestore> {
    let ok = |watch, restored| MobRestore {
        watch,
        restored,
        state_lost: false,
        error: None,
        junk: None,
        copy_key: None,
        copied: true,
        from_sidecar: false,
    };
    // An unusable backup file may have held newer state than the safety
    // file, but it never hides the safety file's own MOB.
    let bad_backup = match mob_sidecar::read(sidecar) {
        Ok(None) => None,
        Ok(Some(json)) => match serde_json::from_str::<SavedMob>(&json) {
            // Newest state: an older version left this file, and nothing
            // writes it now; it is removed after the first good save.
            Ok(saved) if saved_mob_is_usable(&saved) => {
                let mut r = ok(MobWatch::restore(saved, now), true);
                r.from_sidecar = true;
                return Ok(r);
            }
            Ok(_) => Some("not usable".to_string()),
            Err(e) => Some(format!("unreadable ({e})")),
        },
        Err(e) => Some(format!("could not be read ({e})")),
    };
    let Some(why) = bad_backup else {
        return restore_from_database(store, now);
    };
    let kept = match mob_sidecar::keep_bad(sidecar) {
        Ok(bad) => format!("a copy is in {}", bad.display()),
        Err(e) => format!("the file could not be kept: {e}"),
    };
    let r = restore_from_database(store, now)?;
    if r.restored {
        let msg = format!(
            "The MOB backup file was {why} and may have held newer state ({kept}); \
             showing the saved MOB"
        );
        eprintln!("dhruva: {msg}");
        return Ok(MobRestore {
            error: Some(msg),
            ..r
        });
    }
    if r.state_lost {
        // The database MOB is unreadable too: its copy is kept, and the
        // alarm sounds.
        eprintln!("dhruva: the MOB backup file was {why} ({kept})");
        return Ok(r);
    }
    Ok(sidecar_lost(why_text(&why, &kept), now))
}

/// The saved MOB in the `mob` key, as `restore_mob` reads it.
fn restore_from_database(store: &SafetyStore, now: DateTime<Utc>) -> Result<MobRestore> {
    let ok = |watch, restored| MobRestore {
        watch,
        restored,
        state_lost: false,
        error: None,
        junk: None,
        copy_key: None,
        copied: true,
        from_sidecar: false,
    };
    let Some(json) = store.get(KEY_MOB)? else {
        return Ok(ok(MobWatch::new(), false));
    };
    let why = match serde_json::from_str::<SavedMob>(&json) {
        Ok(saved) if saved_mob_is_usable(&saved) => {
            return Ok(ok(MobWatch::restore(saved, now), true));
        }
        Ok(_) => "not usable".to_string(),
        Err(e) => format!("unreadable ({e})"),
    };
    eprintln!("dhruva: stored MOB is {why}: {json}");
    // The key is chosen first and kept even if the write to it fails.
    let (copy_key, copied, msg) = match find_unreadable_key(|k| store.get(k), &json) {
        Ok((key, there)) => match if there {
            Ok(())
        } else {
            store.set(&key, &json)
        } {
            Ok(()) => {
                let msg = state_lost_text(&key);
                (Some(key), true, msg)
            }
            Err(e) => {
                let msg =
                    format!("{MOB_STATE_LOST_TEXT} (the unreadable copy could not be kept: {e})");
                (Some(key), false, msg)
            }
        },
        Err(e) => {
            let msg = format!("{MOB_STATE_LOST_TEXT} (the unreadable copy could not be kept: {e})");
            (None, false, msg)
        }
    };
    if copied {
        eprintln!("dhruva: {msg}");
    } else {
        eprintln!("dhruva: could not keep a copy of the unreadable MOB: {msg}");
    }
    Ok(MobRestore {
        watch: MobWatch::state_lost(now),
        restored: false,
        state_lost: true,
        error: Some(msg),
        junk: Some(json),
        copy_key,
        copied,
        from_sidecar: false,
    })
}

fn why_text(why: &str, kept: &str) -> String {
    format!("the backup file is {why}; {kept}")
}

/// The backup file may have held a MOB and cannot be used, and the safety file
/// holds none: sound `StateLost`, never silence.
fn sidecar_lost(detail: String, now: DateTime<Utc>) -> MobRestore {
    let msg = format!("{MOB_STATE_LOST_TEXT} ({detail})");
    eprintln!("dhruva: {msg}");
    MobRestore {
        watch: MobWatch::state_lost(now),
        restored: false,
        state_lost: true,
        error: Some(msg),
        junk: None,
        copy_key: None,
        copied: true,
        from_sidecar: false,
    }
}

/// The widest offset from UTC taken as real (the zones in use are -12 to +14
/// hours).
const MAX_UTC_OFFSET_MIN: u32 = 18 * 60;

/// `MOB {n} {HH:MM}`: a saved mark's name, with the time of its press in the
/// device's local time. An absurd offset gives UTC instead, marked `Z`.
fn mob_mark_name(number: u32, pressed_at: DateTime<Utc>, utc_offset_min: i32) -> String {
    let (at, zone) = if utc_offset_min.unsigned_abs() <= MAX_UTC_OFFSET_MIN {
        (pressed_at + Duration::minutes(utc_offset_min.into()), "")
    } else {
        (pressed_at, "Z")
    };
    format!("MOB {number} {}{zone}", at.format("%H:%M"))
}

/// The name of the track a MOB press starts.
fn mob_track_name(now: DateTime<Utc>) -> String {
    format!("MOB {}", now.format("%Y-%m-%d %H:%MZ"))
}

/// The track that records during the MOB (the `mob_track` key of the safety
/// file), so that a restart goes on with it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct MobTrack {
    id: Uuid,
    /// Only used to make the row of one of ours again.
    #[serde(default)]
    name: String,
    #[serde(default)]
    started: DateTime<Utc>,
    /// Man overboard started it.
    #[serde(default)]
    ours: bool,
    /// It is stopped: main may still name it, and it is not taken up.
    #[serde(default)]
    ended: bool,
    /// A person's track that ours displaced, to record again after it.
    #[serde(default)]
    resume: Option<Uuid>,
}

impl MobTrack {
    fn persons(id: Uuid, now: DateTime<Utc>) -> MobTrack {
        MobTrack {
            id,
            name: String::new(),
            started: now,
            ours: false,
            ended: false,
            resume: None,
        }
    }

    fn json(&self) -> Option<String> {
        serde_json::to_string(self)
            .map_err(|e| eprintln!("dhruva: cannot write the MOB track: {e}"))
            .ok()
    }
}

/// The stored MOB track. One that cannot be read is logged and is none.
fn read_mob_track(store: &SafetyStore) -> Option<MobTrack> {
    let json = store
        .get(KEY_MOB_TRACK)
        .map_err(|e| eprintln!("dhruva: the MOB track could not be read: {e}"))
        .ok()??;
    serde_json::from_str(&json)
        .map_err(|e| eprintln!("dhruva: stored MOB track is unreadable ({e}): {json}"))
        .ok()
}

/// The safety file was locked by someone else: its wait is used up.
fn file_busy(e: &EngineError) -> bool {
    let text = e.to_string();
    text.contains("locked") || text.contains("busy")
}

/// The track at a Clear.
enum ClearTrack {
    /// Man overboard's own track is recording: it ends with the MOB.
    /// `written`: the safety file says so.
    Ours { id: Uuid, written: bool },
    /// The person's, stopped, or none: it goes on as it is.
    NotOurs,
}

/// Take the MOB out of the safety file, and in the same write say what
/// became of its track; `set` is written with it. The track alone never
/// fails this: the MOB then goes without it.
fn write_clear(core: &mut Core, set: &[(&str, &str)], now: DateTime<Utc>) -> Result<ClearTrack> {
    let recording = core.recording.as_ref().map(|r| r.id);
    let ours = core
        .mob_track
        .as_ref()
        .filter(|t| t.ours && !t.ended && recording == Some(t.id));
    let id = ours.map(|t| t.id);
    let ended = ours.and_then(|t| {
        MobTrack {
            ended: true,
            ..t.clone()
        }
        .json()
    });
    // An ended track's key stays: main may still name that track.
    let keep = id.is_none() && core.mob_track.as_ref().is_some_and(|t| t.ended);
    let mut with_track = set.to_vec();
    let mut delete = vec![KEY_MOB];
    if let Some(json) = &ended {
        with_track.push((KEY_MOB_TRACK, json.as_str()));
    } else if id.is_none() && !keep {
        delete.push(KEY_MOB_TRACK);
    }
    let mut written = true;
    if let Err(e) = core.safety.write(&with_track, &delete) {
        if file_busy(&e) || keep {
            return Err(e);
        }
        core.safety.write(set, &[KEY_MOB])?;
        eprintln!("dhruva: could not save the MOB track (will retry): {e}");
        core.mob_track_next_retry = Some(now + MOB_SAVE_RETRY);
        written = false;
    }
    Ok(match id {
        Some(id) => ClearTrack::Ours { id, written },
        None => ClearTrack::NotOurs,
    })
}

/// Replace `core.mob_track`, remembering an ended one.
fn set_mob_track(core: &mut Core, new: impl Into<Option<MobTrack>>) {
    let new = new.into();
    if let Some(ended) = core.mob_track.as_ref().filter(|t| t.ended) {
        core.mob_track_ended = Some((ended.id, ended.resume));
    }
    core.mob_track_dirty = new.is_some();
    core.mob_track = new;
}

/// Track `t` is ended: main may still name it, so remember it, and never
/// record it again after our own track.
fn remember_ended_mob_track(core: &mut Core, t: &MobTrack) {
    core.mob_track_ended = Some((t.id, t.resume));
    if let Some(m) = core.mob_track.as_mut()
        && m.resume == Some(t.id)
    {
        m.resume = t.resume;
        core.mob_track_dirty = true;
    }
}

/// The latest ended track and what it had displaced.
fn ended_mob_track(core: &Core) -> Option<(Uuid, Option<Uuid>)> {
    core.mob_track
        .as_ref()
        .filter(|t| t.ended)
        .map(|t| (t.id, t.resume))
        .or(core.mob_track_ended)
}

/// Track `id` is deleted: it is not recorded again after ours.
fn forget_resume(core: &mut Core, id: Uuid) {
    if let Some(t) = core.mob_track.as_mut()
        && t.resume == Some(id)
    {
        t.resume = None;
        core.mob_track_dirty = true;
    }
    if let Some((_, resume)) = core.mob_track_ended.as_mut()
        && *resume == Some(id)
    {
        *resume = None;
    }
}

/// The recording stops during a MOB, by the person or because its track is
/// gone: a restart takes up neither it nor what it displaced.
fn end_recording_in_mob(core: &mut Core, now: DateTime<Utc>) {
    if let Some(id) = core.recording.as_ref().map(|r| r.id)
        && core.mob_track.as_ref().is_none_or(|t| t.id != id)
    {
        set_mob_track(core, MobTrack::persons(id, now));
    }
    if let Some(t) = core.mob_track.as_mut() {
        t.ended = true;
        t.resume = None;
        core.mob_track_dirty = true;
    }
}

/// While the MOB is active: start a man overboard track if none records, or
/// else note that the recording one is the person's. The track row and the
/// recording setting are queued for main; the id is known at once, so the
/// points follow without waiting.
fn start_mob_track(core: &mut Core, q: &TrackQueue, now: DateTime<Utc>) {
    if !core.mob.is_active() {
        return;
    }
    if let Some(id) = core.recording.as_ref().map(|r| r.id) {
        if core
            .mob_track
            .as_ref()
            .is_none_or(|t| t.id != id || t.ended)
        {
            set_mob_track(core, MobTrack::persons(id, now));
        }
        return;
    }
    let id = Uuid::new_v4();
    let name = mob_track_name(now);
    core.recording = Some(Recording { id, last: None });
    core.mob_track_seq += 1;
    q.push(TrackOp::Start {
        id,
        name: name.clone(),
        started: now,
    });
    set_mob_track(
        core,
        MobTrack {
            name,
            ours: true,
            ..MobTrack::persons(id, now)
        },
    );
}

/// Stop recording a track the writer found deleted. During a MOB another one
/// starts.
fn track_gone(core: &mut Core, q: &TrackQueue, now: DateTime<Utc>) {
    while let Some(gone) = q.take_gone() {
        forget_resume(core, gone);
        if core.recording.as_ref().is_some_and(|r| r.id == gone) {
            eprintln!("dhruva: recording track {gone} no longer exists");
            if core.mob.is_active() {
                end_recording_in_mob(core, now);
            }
            core.recording = None;
            q.push(TrackOp::Stop);
            start_mob_track(core, q, now);
        }
    }
}

/// Queue a point for the recording track. Called with `core` held: it only
/// takes the queue's lock, never the file. A point the full queue refuses is
/// dropped (the queue counts and logs it). Called for every fix that can be
/// recorded, so `now` is noted also when no track records.
fn record_track_point(core: &mut Core, q: &TrackQueue, fix: &PositionFix, now: DateTime<Utc>) {
    core.last_recordable_at = Some(now);
    track_gone(core, q, now);
    let Some(rec) = core.recording.as_mut() else {
        return;
    };
    let due = match &rec.last {
        None => true,
        Some(last) => {
            distance_nm(last.pos, fix.pos) * M_PER_NM >= TRACK_MIN_DIST_M
                || last
                    .time
                    .is_none_or(|t| (fix.time - t).abs() >= TRACK_MIN_INTERVAL)
        }
    };
    if !due {
        return;
    }
    let p = TrackPoint {
        pos: fix.pos,
        time: Some(fix.time),
        segment: 0,
    };
    if q.push(TrackOp::Point {
        id: rec.id,
        p: p.clone(),
    }) {
        rec.last = Some(p);
    }
}

// Tides: the logic is in `tides.rs`.

/// The settings store, for `tides.rs`.
struct DataSettings<'a>(&'a Mutex<DataSlot>);

impl crate::tides::Settings for DataSettings<'_> {
    fn get(&self, key: &str) -> Result<Option<String>> {
        lock(self.0).store()?.get_setting(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<()> {
        lock(self.0).store()?.set_setting(key, value)
    }
}

/// Sends `TidesChanged` while the engine is alive.
fn tide_notify(inner: &Arc<Inner>) -> crate::tides::Notify {
    let weak = Arc::downgrade(inner);
    Arc::new(move || {
        if let Some(i) = weak.upgrade() {
            i.emit(EngineEvent::TidesChanged);
        }
    })
}

impl Engine {
    /// The tide data sources: the user's first (in order), then the
    /// built-in XTide, then TICON.
    pub fn tide_sources(&self) -> Vec<crate::tides::TideSourceInfo> {
        self.inner.tides.sources()
    }

    /// Copy tide files (TCD, or IDX with its HARMONIC file) into the data
    /// folder and load them. A file already listed is not added again.
    pub fn add_tide_files(&self, paths: &[PathBuf]) -> Result<()> {
        self.inner.tides.add_files(
            paths,
            &DataSettings(&self.inner.data),
            tide_notify(&self.inner),
        )
    }

    /// Remove a user source and delete its copy.
    pub fn remove_tide_source(&self, key: &str) -> Result<()> {
        self.inner.tides.remove(
            key,
            &DataSettings(&self.inner.data),
            tide_notify(&self.inner),
        )
    }

    /// Move a user source up or down the priority list.
    pub fn move_tide_source(&self, key: &str, up: bool) -> Result<()> {
        self.inner.tides.move_source(
            key,
            up,
            &DataSettings(&self.inner.data),
            tide_notify(&self.inner),
        )
    }

    pub fn set_builtin_tides_enabled(&self, key: &str, on: bool) -> Result<()> {
        self.inner.tides.set_builtin_enabled(
            key,
            on,
            &DataSettings(&self.inner.data),
            tide_notify(&self.inner),
        )
    }

    /// Stations in `bounds` with their state at `at`: at most `max`,
    /// reference stations first. Empty until the library has loaded.
    pub fn tide_stations_in(
        &self,
        bounds: dhruva_core::Bounds,
        at: DateTime<Utc>,
        max: usize,
    ) -> Vec<dhruva_tides::StationState> {
        self.inner.tides.stations_in(bounds, at.timestamp(), max)
    }

    /// The last position if it is usable and not old.
    fn current_pos(&self) -> Option<LatLon> {
        self.last_fix()
            .filter(|f| usable_for_nav(f) && !self.position_is_old())
            .map(|f| f.pos)
    }

    /// The curve and events of a station, and its distance (nm) and bearing
    /// (deg true) from the last usable fix, if there is one and it is not old.
    pub fn tide_prediction(
        &self,
        id: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<(dhruva_tides::Prediction, Option<(f64, f64)>)> {
        self.inner
            .tides
            .prediction(id, from.timestamp(), to.timestamp(), self.current_pos())
    }

    /// A station at `at` ("now" for its sheet) with its next turn, and its
    /// distance (nm) and bearing (deg true) as in `tide_prediction`.
    pub fn tide_now(
        &self,
        id: &str,
        at: DateTime<Utc>,
    ) -> Result<(dhruva_tides::TideNow, Option<(f64, f64)>)> {
        self.inner.tides.now(id, at.timestamp(), self.current_pos())
    }

    /// The UTC start and end of a calendar day in the station's own zone.
    pub fn tide_station_day(
        &self,
        id: &str,
        date: chrono::NaiveDate,
    ) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
        use chrono::Datelike;
        let (a, b) = self
            .inner
            .tides
            .station_day(id, date.year(), date.month(), date.day())?;
        let utc = |s: i64| {
            DateTime::from_timestamp(s, 0)
                .ok_or_else(|| EngineError::Tide("day out of range".into()))
        };
        Ok((utc(a)?, utc(b)?))
    }

    /// Wait until the tide library has no load running or waiting. Test
    /// hook. False on timeout.
    #[doc(hidden)]
    pub fn wait_for_tides(&self, timeout: std::time::Duration) -> bool {
        self.inner.tides.wait(timeout)
    }
}

/// Tell plugins which route is followed and which one a MOB suspended, as
/// `core` has them (after a restore).
fn publish_follow(nav: &crate::plugins::services::NavPub, core: &Core) {
    nav.set_active(core.follower.as_ref().map(|f| active_info(f.route())));
    nav.set_suspended(core.suspended.as_ref().map(|f| active_info(f.route())));
}

/// What a plugin reads of the active route, built when it is activated.
fn active_info(route: &Route) -> crate::plugins::services::ActiveInfo {
    let points: Vec<dhruva_plugin_protocol::LatLon> = route
        .points
        .iter()
        .map(|w| dhruva_plugin_protocol::LatLon {
            lat_deg: w.pos.lat,
            lon_deg: w.pos.lon,
        })
        .collect();
    let length_nm = route
        .points
        .windows(2)
        .map(|w| dhruva_core::distance_nm(w[0].pos, w[1].pos))
        .sum();
    crate::plugins::services::ActiveInfo {
        id: route.id.to_string(),
        name: route.name.clone(),
        legs: u32::try_from(route.points.len().saturating_sub(1)).unwrap_or(u32::MAX),
        length_nm,
        points,
    }
}

/// The charts as `chart-query` reads them (plugin spec §7.5): every ENC and
/// CM93 cell on the device and every base map, whatever the groups and the
/// hidden list say (those are about what is drawn). Of several copies of an
/// ENC cell only the newest that can be read is used. Calls come from the
/// plugin chart worker; the `charts` lock is held only to clone what is
/// needed, never `core`.
struct EngineCharts {
    inner: Weak<Inner>,
    snap: Mutex<Option<Arc<ChartSnap>>>,
    seq: AtomicU64,
    /// See `ChartData::load_failures`.
    failures: AtomicU64,
}

/// What a catalog holds that `chart-query` reads, listed once for a
/// catalog.
struct ChartSnap {
    catalog: Arc<Catalog>,
    seq: u64,
    /// The ENCs, the copies of one cell together, newest first.
    enc: Vec<Vec<Arc<dyn ChartSource>>>,
    cm93: Vec<Arc<dyn ChartSource>>,
    basemaps: Vec<Arc<dyn ChartSource>>,
}

impl EngineCharts {
    fn new(inner: Weak<Inner>) -> EngineCharts {
        EngineCharts {
            inner,
            snap: Mutex::new(None),
            seq: AtomicU64::new(0),
            failures: AtomicU64::new(0),
        }
    }

    /// The listing for the catalog now installed (made again after a scan
    /// installs another).
    fn snap(&self) -> Option<Arc<ChartSnap>> {
        let inner = self.inner.upgrade()?;
        let catalog = lock(&inner.charts).catalog.clone();
        let mut held = lock(&self.snap);
        if let Some(s) = held.as_ref()
            && Arc::ptr_eq(&s.catalog, &catalog)
        {
            return Some(s.clone());
        }
        let (mut enc, mut cm93, mut basemaps) = (Vec::new(), Vec::new(), Vec::new());
        for src in catalog.sources() {
            let info = src.info();
            if src.as_vector().is_some() {
                enc.push(src.clone());
            } else if src.as_cm93().is_some() {
                cm93.push(src.clone());
            } else if info.kind == dhruva_charts::ChartKind::Basemap {
                basemaps.push(src.clone());
            }
        }
        // Copies of one cell go together; every other cell alone.
        let mut alone: Vec<Option<Arc<dyn ChartSource>>> = enc.iter().cloned().map(Some).collect();
        let mut groups: Vec<Vec<Arc<dyn ChartSource>>> = dhruva_charts::copies::copies(&enc)
            .into_iter()
            .map(|g| g.into_iter().filter_map(|i| alone[i].take()).collect())
            .collect();
        groups.extend(alone.into_iter().flatten().map(|c| vec![c]));
        let enc = groups;
        let s = Arc::new(ChartSnap {
            catalog,
            seq: self.seq.fetch_add(1, Ordering::Relaxed) + 1,
            enc,
            cm93,
            basemaps,
        });
        *held = Some(s.clone());
        Some(s)
    }
}

impl crate::plugins::chart_query::ChartData for EngineCharts {
    fn generation(&self) -> u64 {
        let Some(s) = self.snap() else { return 0 };
        // A change of CM93 offsets moves the cells, so it is a new
        // generation too.
        let offsets: u64 = s
            .cm93
            .iter()
            .filter_map(|c| c.as_cm93().map(|c| c.offset_version()))
            .sum();
        (s.seq << 32) | (offsets & 0xffff_ffff)
    }

    fn cells_in(&self, b: &dhruva_core::Bounds) -> Vec<crate::plugins::chart_query::CellRef> {
        let Some(s) = self.snap() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for copies in &s.enc {
            if !copies.iter().any(|c| c.info().bounds.intersects(b)) {
                continue;
            }
            // The newest that can be read, even one that does not reach
            // here: then nothing is read for this cell.
            for src in copies {
                // A cell that cannot be read is left out, so its area counts
                // as not covered.
                // A reader that panics on a bad file is a bad cell too.
                let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    src.as_vector().map(|e| e.prepared())
                }));
                let Ok(Some(Ok(cell))) = got else {
                    self.failures.fetch_add(1, Ordering::Relaxed);
                    continue;
                };
                let info = src.info();
                if info.bounds.intersects(b) {
                    out.push(crate::plugins::chart_query::CellRef {
                        name: info.name.clone(),
                        rank: crate::plugins::chart_query::enc_rank(info.scale),
                        cell,
                    });
                }
                break;
            }
        }
        out
    }

    fn cells_for_tile(&self, id: dhruva_core::TileId) -> Vec<crate::plugins::chart_query::CellRef> {
        let mut out = self.cells_in(&dhruva_core::tile_bounds(id));
        let Some(s) = self.snap() else { return out };
        let mut cm93_bad: Cm93BadCells = Vec::new();
        for set in &s.cm93 {
            let Some(set) = set.as_cm93() else { continue };
            let got =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| set.finest_cells_for(id)));
            let Ok(got) = got else {
                self.failures.fetch_add(1, Ordering::Relaxed);
                continue;
            };
            // A bad cell is remembered, and left out until a new catalog.
            // With that list full it may be skipped now and read later.
            if set.bad_cells() >= dhruva_charts::cm93::MAX_BAD_CELLS {
                self.failures.fetch_add(1, Ordering::Relaxed);
            }
            for (level, path, cell) in got.cells {
                out.push(crate::plugins::chart_query::CellRef {
                    name: path.display().to_string(),
                    rank: crate::plugins::chart_query::cm93_rank(level),
                    cell,
                });
            }
            // A bad cell is reported by the first reader only, so a check
            // that meets it first passes it on, as the drawing does.
            for (cell, why) in got.newly_bad {
                eprintln!("dhruva: CM93 cell skipped: {}: {why}", cell.display());
                cm93_bad.push((set.root().to_path_buf(), cell, why));
            }
        }
        if !cm93_bad.is_empty()
            && let Some(inner) = self.inner.upgrade()
        {
            let new = lock(&inner.charts).cm93_cells_bad(cm93_bad);
            if new {
                inner.emit(EngineEvent::ChartsChanged);
            }
        }
        out
    }

    fn load_failures(&self) -> u64 {
        self.failures.load(Ordering::Relaxed)
    }

    fn base_land(&self, b: &dhruva_core::Bounds) -> Vec<Vec<Vec<LatLon>>> {
        let Some(s) = self.snap() else {
            return Vec::new();
        };
        s.basemaps
            .iter()
            .filter(|m| m.info().bounds.intersects(b))
            .flat_map(|m| m.land_in(b))
            .collect()
    }

    fn safety_depth_m(&self) -> f64 {
        self.inner
            .upgrade()
            .map_or(S52Settings::default().safety_m, |i| {
                lock(&i.charts).s52.safety_m
            })
    }
}

/// Navigation reads for plugins. Marks, routes and tracks come from the
/// second database connection (`aux`), the variation from the model; none
/// of it takes `core`, and `aux` is held for one bounded query at a time.
struct EngineNav {
    /// Only the plugin nav thread uses it.
    db: Arc<Aux>,
    inner: Weak<Inner>,
    publ: Arc<crate::plugins::services::NavPub>,
}

impl EngineNav {
    fn inner(&self) -> std::result::Result<Arc<Inner>, String> {
        self.inner
            .upgrade()
            .ok_or_else(|| "the engine is closing".to_string())
    }

    /// One read of the plugins' database connection, held to its time
    /// budget: SQLite stops a statement that runs past it, the row loops
    /// check it, and a read that finished late counts as too big as well
    /// (so a slow disk cannot hold the nav thread for long).
    fn budgeted<T>(
        &self,
        read: impl FnOnce(&Store) -> Result<T>,
    ) -> std::result::Result<T, crate::plugins::services::NavError> {
        use crate::plugins::services::NAV_BUDGET;
        let db = match self.db.get() {
            Ok(db) => db,
            Err(e) => return Err(NavError::Failed(e.to_string())),
        };
        db.set_read_budget(Some(NAV_BUDGET));
        self.publ.test_delay();
        let out = read(&db);
        let late = db.read_expired();
        db.set_read_budget(None);
        match out {
            _ if late => Err(NavError::TooBig),
            Ok(v) => Ok(v),
            Err(e) => Err(NavError::Failed(e.to_string())),
        }
    }

    /// Write the track points and recording changes queued so far, as the
    /// engine's own track reads do. The recording id is only right once
    /// they are written, so a queue that does not drain in time refuses
    /// the read rather than show a track being recorded.
    fn tracks_written(&self) -> std::result::Result<(), NavError> {
        let inner = self.inner().map_err(NavError::Failed)?;
        if inner.tracks.flush(crate::plugins::services::NAV_BUDGET) {
            Ok(())
        } else {
            Err(NavError::Failed("track writes still queued".into()))
        }
    }

    /// The track being recorded, which a plugin without Position must not
    /// see. It is saved in the settings whenever one is recording, so
    /// `core` need not be asked.
    fn recording(db: &Store) -> Result<Option<Uuid>> {
        Ok(db
            .get_setting(KEY_RECORDING)?
            .and_then(|s| Uuid::parse_str(&s).ok()))
    }
}

fn mark_data(w: &Waypoint) -> dhruva_plugin_protocol::MarkData {
    dhruva_plugin_protocol::MarkData {
        id: w.id.to_string(),
        name: crate::plugins::services::short(&w.name),
        at: dhruva_plugin_protocol::LatLon {
            lat_deg: w.pos.lat,
            lon_deg: w.pos.lon,
        },
    }
}

use crate::plugins::services::NavError;

impl crate::plugins::services::NavSource for EngineNav {
    fn marks_in_box(
        &self,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        limit: usize,
    ) -> std::result::Result<Vec<dhruva_plugin_protocol::MarkData>, NavError> {
        let (marks, _) = self.budgeted(|db| db.marks_in_box(south, west, north, east, limit))?;
        Ok(marks.iter().map(mark_data).collect())
    }

    fn mark(
        &self,
        id: Uuid,
    ) -> std::result::Result<Option<dhruva_plugin_protocol::MarkData>, NavError> {
        let w = self.budgeted(|db| db.get_waypoint(id))?;
        Ok(w.as_ref().map(mark_data))
    }

    fn routes(
        &self,
        limit: usize,
    ) -> std::result::Result<Vec<dhruva_plugin_protocol::RouteSummary>, NavError> {
        let (list, _) = self.budgeted(|db| db.list_routes_page(0, limit))?;
        Ok(list
            .into_iter()
            .map(|r| dhruva_plugin_protocol::RouteSummary {
                id: r.id.to_string(),
                name: crate::plugins::services::short(&r.name),
                length_nm: r.length_nm,
            })
            .collect())
    }

    fn route(
        &self,
        id: Uuid,
    ) -> std::result::Result<Option<dhruva_plugin_protocol::RouteData>, NavError> {
        match self.budgeted(|db| match db.get_route(id) {
            Ok(r) => Ok(Some(r)),
            Err(EngineError::NotFound) => Ok(None),
            Err(e) => Err(e),
        })? {
            Some(r) => Ok(Some(dhruva_plugin_protocol::RouteData {
                name: crate::plugins::services::short(&r.name),
                points: r
                    .points
                    .iter()
                    .take(dhruva_plugin_protocol::MAX_ROUTE_POINTS)
                    .map(|w| dhruva_plugin_protocol::LatLon {
                        lat_deg: w.pos.lat,
                        lon_deg: w.pos.lon,
                    })
                    .collect(),
            })),
            None => Ok(None),
        }
    }

    fn tracks(
        &self,
        offset: usize,
        limit: usize,
        hide_recording: bool,
    ) -> std::result::Result<(Vec<dhruva_plugin_protocol::TrackInfo>, u32), NavError> {
        self.tracks_written()?;
        let (list, total) = self.budgeted(|db| {
            let skip = if hide_recording {
                Self::recording(db)?
            } else {
                None
            };
            db.list_tracks_page(offset, limit, skip)
        })?;
        Ok((
            list.into_iter()
                .map(|t| dhruva_plugin_protocol::TrackInfo {
                    id: t.id.to_string(),
                    name: crate::plugins::services::short(&t.name),
                    points: u32::try_from(t.points).unwrap_or(u32::MAX),
                    length_nm: t.length_nm,
                })
                .collect(),
            u32::try_from(total).unwrap_or(u32::MAX),
        ))
    }

    fn track(
        &self,
        id: Uuid,
        from_utc_ms: Option<i64>,
        to_utc_ms: Option<i64>,
        max_points: usize,
        hide_recording: bool,
    ) -> std::result::Result<Option<dhruva_plugin_protocol::TrackData>, NavError> {
        self.tracks_written()?;
        let t = self.budgeted(|db| {
            if hide_recording && Self::recording(db)? == Some(id) {
                return Ok(None);
            }
            db.track_thinned(id, from_utc_ms, to_utc_ms, max_points)
        })?;
        Ok(t.map(|t| dhruva_plugin_protocol::TrackData {
            name: crate::plugins::services::short(&t.name),
            points: t
                .points
                .into_iter()
                .map(|(ms, p)| {
                    (
                        ms,
                        dhruva_plugin_protocol::LatLon {
                            lat_deg: p.lat,
                            lon_deg: p.lon,
                        },
                    )
                })
                .collect(),
        }))
    }

    fn variation_deg_east(
        &self,
        at: dhruva_plugin_protocol::LatLon,
    ) -> std::result::Result<f64, NavError> {
        let inner = self.inner()?;
        // The model lock only: `core` is never taken here.
        let model = inner
            .model
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .model
            .clone();
        let v = variation::compute(
            &model,
            self.publ.variation_source(),
            LatLon {
                lat: at.lat_deg,
                lon: at.lon_deg,
            },
            (inner.clock)(),
            self.publ.device_time(),
        );
        Ok(v.var_deg)
    }

    fn active(&self) -> Option<Arc<crate::plugins::services::ActiveInfo>> {
        self.publ.active()
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // A tide load still running stops writing; it is not joined.
        self.tides.close();
        // Tells the plugin threads to stop and kills the host. Joins nothing.
        if let Some(p) = self.plugins.get() {
            p.shutdown();
        }
    }
}
