// SPDX-License-Identifier: GPL-3.0-or-later

//! Plugin vector layers (spec §9.2, plan Task 14).
//!
//! A plugin gives features in lat/lon with colour roles; the engine keeps
//! them, cuts them into tiles of the `DDL3` draw list (the format the chart
//! uses, so the app's painter draws both) and caches the lists in a cache of
//! its own. The chart path never calls in here: `render_tile_with_vectors`
//! and the chart's draw-list cache do not know plugin layers exist.
//!
//! # Threads and locks
//!
//! The supervisor stores what a plugin sends (`part`, `commit`, `set`,
//! `remove`) under one short mutex and never builds a tile. Tiles are built
//! on a pool of two worker threads (`dhruva-plugin-tile`) with a budget of
//! 500 ms each; a tile over budget is `None`, not an error, and is not
//! cached. Nothing here takes the engine's `core` lock.
//!
//! # What is held
//!
//! Per layer: the live features (validated: a feature with a bad number is
//! dropped and counted), at most one newer set waiting out the one-second
//! rule (a layer is replaced at most once a second; the latest of the faster
//! ones wins), and at most one layer being received in parts. All three
//! count against the engine-side plugin data cap (128 MiB, 64 MiB on
//! Android); a layer is also capped at 32 MiB encoded and 200,000 features.
//! A layer over its own cap is refused with a strike; one that does not fit
//! because other plugins hold a lot is refused without one. In both cases
//! the old layer stays.
//!
//! # Time-based layers
//!
//! A layer sent with a time range for each feature is a time-based layer. It
//! is the same layer in every other way: the same caps (a time-based layer
//! counts as a layer; its ranges count in its bytes and memory), parts and
//! one-second rule. A tile holds the features whose range holds the chart
//! time (`from <= time <= to`); a feature with a backwards range or a time
//! outside 1970 to 9999 is left out and counted with the bad numbers. The
//! cache key of a tile carries which of the layer's range edges the time is
//! past, so a tile is built again only when the set of shown features
//! changes. The distinct `from` times (at most [`MAX_TIME_STEPS`]) are kept
//! for the time bar.
//!
//! # Tiling
//!
//! Coordinates are Web Mercator world pixels at the tile's zoom, then tile
//! units (16 per pixel). A feature that crosses ±180° is unwrapped along its
//! points (a jump of more than 180° is a crossing, not a trip round the
//! world) and drawn in each world copy that meets the tile. Latitude is
//! clamped to the Web Mercator limit by `lonlat_to_world_px`. A per-layer
//! grid of zoom-8 tiles (built the first time a tile is asked for, on a
//! worker) says which features may touch a tile; a feature that would
//! touch more than 64 buckets is in a list every tile checks.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, channel, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dhruva_core::{Bounds, LatLon as Geo, TileId, lonlat_to_world_px, wrap_offsets};
use dhruva_plugin_protocol::{
    ColourRole, Feature, Geometry, LatLon, LineStyle, MAX_FEATURES, MAX_LAYER_BYTES,
    MAX_OFFER_ITEMS, PluginSymbol, Symbol, TimeRange, check_time_range,
};
use dhruva_s52::drawlist::{DrawItem, DrawList, LineKind};
use dhruva_s52::{
    CacheKey, DrawListCache, LOGICAL_PX_PER_MM, Library, MAX_FILL_VERTICES, fill_ring,
    tile_clip_line, tile_clip_ring,
};

use super::field_render::glyphs;
use super::lock;
use super::services::{LOG_LINES_PER_SECOND, LogGate, strip_text};
use super::validate::{MAX_DETAILS_CHARS, MAX_LABEL_CHARS};
use super::view_box::ViewBox;

/// Engine-side plugin data, all plugins together (spec §6.6).
#[cfg(not(target_os = "android"))]
pub const DATA_BYTES: usize = 128 << 20;
#[cfg(target_os = "android")]
pub const DATA_BYTES: usize = 64 << 20;

/// The draw lists of plugin layers (spec §6.6).
#[cfg(not(target_os = "android"))]
pub const CACHE_BYTES: usize = 16 << 20;
#[cfg(target_os = "android")]
pub const CACHE_BYTES: usize = 8 << 20;

/// Most steps a time-based layer gives the time bar (distinct `from-ms`
/// times; more are thinned evenly, the first and the last kept).
pub const MAX_TIME_STEPS: usize = 500;
/// One tile may take this long to build.
pub const TILE_BUDGET: Duration = Duration::from_millis(500);
/// A layer is replaced at most this often.
pub const MIN_GAP: Duration = Duration::from_secs(1);
/// Longest label on the chart, in chars.
pub const LABEL_CHARS: usize = 100;
/// Area fills never cover more than this of what is under them: 50% in Day
/// and Dusk, 35% at Night (as a draw-list alpha).
pub const FILL_ALPHA_CAP: u8 = 128;
pub const FILL_ALPHA_CAP_NIGHT: u8 = 89;
/// A tap cannot tell apart what is this close to being as near, px.
const SAME_PX: f64 = 4.0;
/// Where a tap finds a time: how far the nearest timed point or way is, the
/// time, and the places the time came from.
pub(crate) struct TimeHit {
    nearest_px: f64,
    pub(crate) time_ms: i64,
    ends: [LatLon; 2],
}
/// The size of a plugin symbol, in millimetres.
const SYMBOL_MM: f64 = 6.0;
/// The flag stands on its place (0,0), unlike the other symbols, which are
/// centred on theirs (units of [`SYMBOL_MM`], y down): its pole, its
/// pennant and the dot that marks the place.
const FLAG_TOP: [f64; 2] = [0.0, -1.0];
const FLAG_TIP: [f64; 2] = [0.55, -0.8];
const FLAG_DOT: f64 = 0.1;
/// Farthest any part of a symbol is from its place (the flag's pole, with a
/// little over for the line's width).
const SYMBOL_REACH: f64 = 1.1;
/// Tile units per pixel (4096 / 256).
const UNITS_PER_PX: f64 = 16.0;
/// Bucket zoom of the grid index.
const INDEX_ZOOM: u8 = 8;
/// A feature touching more buckets than this is checked by every tile.
const MAX_BUCKETS_PER_FEATURE: usize = 64;
/// Most tile jobs waiting for a worker.
const QUEUE_MAX: usize = 32;
const WORKERS: usize = 2;

/// One plugin layer as its row under Layers and the painter see it.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginLayerInfo {
    pub plugin: String,
    pub layer: String,
    pub name: String,
    pub on: bool,
    pub opacity: f32,
    /// The plugin was stopped by a fault: its layer is kept, not updated.
    pub stopped: bool,
    /// A time-based layer: the features shown depend on the chart time.
    pub timed: bool,
    /// Which set of features the chart time shows (equal numbers show the
    /// same features; 0 for a plain layer). A change means the layer's
    /// tiles are out of date.
    pub time_state: u32,
}

/// The row of a plugin's list that a tap on the chart meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelPick {
    pub plugin: String,
    pub panel: String,
    pub node: String,
    pub row: String,
}

/// A place of a plugin's panel that can be dragged on the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginPlace {
    pub plugin: String,
    pub panel: String,
    pub node: String,
    /// The node's own label.
    pub label: String,
    pub at: dhruva_core::LatLon,
}

/// What the engine holds of one layer. Test hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LayerStats {
    pub features: usize,
    /// The layer has a time range for each feature.
    pub timed: bool,
    /// Features of the last set that were left out (bad numbers).
    pub dropped: u32,
    pub bytes: usize,
}

/// Why a layer change was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerError {
    /// Over 32 MiB or 200,000 features. The plugin is struck.
    TooLarge,
    /// The engine's plugin data is full. No strike.
    Budget,
    /// Parts out of order, nothing to commit, wrong count. No strike.
    Order(&'static str),
    /// More than half of the features were bad. No strike.
    MostlyBad,
}

impl LayerError {
    pub fn is_strike(&self) -> bool {
        matches!(self, LayerError::TooLarge)
    }

    pub fn host_error(&self) -> dhruva_plugin_protocol::HostError {
        use dhruva_plugin_protocol::HostError;
        match self {
            LayerError::TooLarge => HostError::TooLarge,
            LayerError::Budget => HostError::Unavailable("plugin data is full".into()),
            LayerError::Order(t) => HostError::InvalidInput((*t).into()),
            LayerError::MostlyBad => {
                HostError::InvalidInput("most of the layer has bad coordinates or times".into())
            }
        }
    }
}

/// What a change did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The layer the app sees changed (`dropped` features were left out).
    Changed { dropped: u32 },
    /// Kept for later: the one-second rule, or a part of a bigger layer.
    Held,
}

/// A time-based layer has a range for each feature; a plain one has none.
fn check_times_match(features: usize, times: usize) -> Result<(), LayerError> {
    if times != 0 && times != features {
        return Err(LayerError::Order(
            "a time-based layer needs one range for each feature",
        ));
    }
    Ok(())
}

// ------------------------------------------------------------ features

fn good_pos(p: &LatLon) -> bool {
    p.lat_deg.is_finite()
        && p.lon_deg.is_finite()
        && p.lat_deg.abs() <= 90.0
        && p.lon_deg.abs() <= 180.0
}

fn clip_text(s: &str, max: usize) -> String {
    strip_text(&s.chars().take(max).collect::<String>())
}

fn clean_label(l: Option<String>) -> Option<String> {
    l.map(|s| clip_text(&s, LABEL_CHARS))
        .filter(|s| !s.trim().is_empty())
}

/// The feature as the engine keeps it, or `None` if it cannot be drawn: a
/// number that is not finite, a position off the globe, a shape with too
/// few points. Text is plain and cut short.
fn clean_feature(mut f: Feature, fallbacks: &AtomicU64) -> Option<Feature> {
    f.id = f.id.map(|s| clip_text(&s, MAX_LABEL_CHARS));
    f.details = f.details.map(|s| clip_text(&s, MAX_DETAILS_CHARS));
    match &mut f.geometry {
        Geometry::Point {
            at,
            rotation_deg,
            label,
            symbol,
        } => {
            if !good_pos(at) || !rotation_deg.is_finite() {
                return None;
            }
            *label = clean_label(label.take());
            // An S-52 symbol is looked up by name now, so a stored feature
            // holds only a name the library knows. An unknown one is a dot
            // (counted): a library update must never stop a layer.
            if let Symbol::S52(name) = symbol
                && !known_s52_name(name)
            {
                *symbol = Symbol::Plugin(PluginSymbol::Dot);
                fallbacks.fetch_add(1, Ordering::Relaxed);
            }
        }
        Geometry::Polyline {
            points,
            width_mm,
            label,
            ..
        } => {
            if points.len() < 2 || !width_mm.is_finite() || !points.iter().all(good_pos) {
                return None;
            }
            *label = clean_label(label.take());
        }
        Geometry::Polygon {
            points, width_mm, ..
        } => {
            if points.len() < 3 || !width_mm.is_finite() || !points.iter().all(good_pos) {
                return None;
            }
        }
        Geometry::Text { at, text } => {
            if !good_pos(at) {
                return None;
            }
            *text = clip_text(text, LABEL_CHARS);
            if text.trim().is_empty() {
                return None;
            }
        }
    }
    Some(f)
}

/// What one entry of the index costs: a tile number and a feature number.
/// The index is one sorted list of them, sized exactly, so this is its
/// real size (a feature in the list every tile checks is charged as one).
const INDEX_ENTRY_BYTES: usize = size_of::<(u32, u32)>();

/// What a feature costs in memory, its index entries included.
fn feature_mem(f: &Feature) -> usize {
    let strings = f.id.as_ref().map_or(0, String::len) + f.details.as_ref().map_or(0, String::len);
    let geometry = match &f.geometry {
        Geometry::Point { label, .. } => label.as_ref().map_or(0, String::len),
        Geometry::Polyline { points, label, .. } => {
            points.len() * size_of::<LatLon>() + label.as_ref().map_or(0, String::len)
        }
        Geometry::Polygon { points, .. } => points.len() * size_of::<LatLon>(),
        Geometry::Text { text, .. } => text.len(),
    };
    size_of::<Feature>()
        + size_of::<ViewBox>()
        + strings
        + geometry
        + index_entries(f) * INDEX_ENTRY_BYTES
}

/// What a time range costs a time-based layer: the range itself and its
/// share of the edges list the shown features are worked out from.
const TIMED_EXTRA_BYTES: usize = size_of::<TimeRange>() + 2 * size_of::<i64>();

/// Whether the S-52 library has a symbol of this name. A name is at most 8
/// ASCII characters, so anything else is unknown without a lookup.
fn known_s52_name(name: &str) -> bool {
    name.len() <= 8 && name.is_ascii() && Library::builtin().symbol(name).is_some()
}

/// The features and ranges of a layer (or a part), checked: a feature that
/// cannot be drawn, or whose range is backwards or outside 1970 to 9999, is
/// left out (with its range) and counted. `times` is empty or has one
/// range for each feature.
fn clean_all(
    features: Vec<Feature>,
    times: Vec<TimeRange>,
    fallbacks: &AtomicU64,
) -> (Vec<Feature>, Vec<TimeRange>, u32, usize) {
    let total = features.len();
    let timed = !times.is_empty();
    let (mut kept, mut kept_times): (Vec<Feature>, Vec<TimeRange>) = if timed {
        features
            .into_iter()
            .zip(times)
            .filter(|(_, t)| check_time_range(t).is_ok())
            .filter_map(|(f, t)| clean_feature(f, fallbacks).map(|f| (f, t)))
            .unzip()
    } else {
        (
            features
                .into_iter()
                .filter_map(|f| clean_feature(f, fallbacks))
                .collect(),
            Vec::new(),
        )
    };
    kept.shrink_to_fit();
    kept_times.shrink_to_fit();
    let dropped = u32::try_from(total - kept.len()).unwrap_or(u32::MAX);
    let mem = kept.iter().map(feature_mem).sum::<usize>() + kept_times.len() * TIMED_EXTRA_BYTES;
    (kept, kept_times, dropped, mem)
}

/// The distinct `from` times of a layer, sorted, at most [`MAX_TIME_STEPS`].
fn time_steps(times: &[TimeRange]) -> Vec<i64> {
    let mut v: Vec<i64> = times.iter().map(|t| t.from_ms).collect();
    v.sort_unstable();
    v.dedup();
    thin_steps(v)
}

/// A sorted list without repeats cut to at most [`MAX_TIME_STEPS`]: more are
/// thinned evenly, the first and the last kept.
pub(crate) fn thin_steps(mut v: Vec<i64>) -> Vec<i64> {
    if v.len() > MAX_TIME_STEPS {
        let n = v.len();
        v = (0..MAX_TIME_STEPS)
            .map(|k| v[k * (n - 1) / (MAX_TIME_STEPS - 1)])
            .collect();
        v.dedup();
    }
    v
}

// -------------------------------------------------------------- storage

/// A layer's features, checked, with their index (made on first use).
struct Stored {
    version: u64,
    features: Vec<Feature>,
    /// The box of each feature, made once when the layer is stored: asked
    /// for on every move of the chart.
    boxes: Vec<ViewBox>,
    /// The box round them all: the early "no". `None` for no features.
    all: Option<ViewBox>,
    /// Empty (a plain layer) or one range for each feature.
    times: Vec<TimeRange>,
    /// The distinct `from` times of `times`, for the time bar.
    steps: Vec<i64>,
    /// Sorted edges of the ranges (`from`, and the moment after `to`): the
    /// shown features change only when a time passes one. Made on first
    /// use.
    edges: OnceLock<Vec<i64>>,
    mem: usize,
    dropped: u32,
    /// Made once, at commit, on a worker (or by the first tile if that
    /// was busy), with no deadline.
    prepared: OnceLock<Prepared>,
    /// Polygons whose fill overran its share of a tile's time: outline
    /// only from then on.
    slow: Mutex<Vec<(u32, u8)>>,
    /// Polygons left without a fill: (number, said in the log yet).
    skipped: Mutex<Vec<(u32, Why, bool)>>,
    hooks: Hooks,
}

impl Drop for Stored {
    fn drop(&mut self) {
        self.hooks.alive.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Stored {
    fn note_skipped(&self, i: u32, why: Why) {
        let mut v = lock(&self.skipped);
        if v.len() < 4096 && !v.iter().any(|e| e.0 == i) {
            v.push((i, why, false));
        }
    }

    /// The polygons left without a fill that the log has not said yet.
    fn take_unsaid(&self) -> Vec<(u32, Why)> {
        let mut v = lock(&self.skipped);
        v.iter_mut()
            .filter(|e| !e.2)
            .map(|e| {
                e.2 = true;
                (e.0, e.1)
            })
            .collect()
    }

    /// Whether feature `i` is shown at `at_ms`: always, in a plain layer.
    fn shows(&self, i: usize, at_ms: i64) -> bool {
        self.times
            .get(i)
            .is_none_or(|t| t.from_ms <= at_ms && at_ms <= t.to_ms)
    }

    /// Which of the range edges `at_ms` is past: 0 for a plain layer. Two
    /// times with the same number show the same features.
    fn time_state(&self, at_ms: i64) -> u32 {
        if self.times.is_empty() {
            return 0;
        }
        let edges = self.edges.get_or_init(|| {
            let mut e: Vec<i64> = self
                .times
                .iter()
                .flat_map(|t| [t.from_ms, t.to_ms.saturating_add(1)])
                .collect();
            e.sort_unstable();
            e.dedup();
            e
        });
        u32::try_from(edges.partition_point(|&e| e <= at_ms)).unwrap_or(u32::MAX)
    }

    fn prepared(&self) -> &Prepared {
        self.prepared.get_or_init(|| {
            self.hooks.prepared.fetch_add(1, Ordering::Relaxed);
            Prepared::build(&self.features)
        })
    }
}

#[derive(Default)]
struct Staging {
    next_seq: u32,
    features: Vec<Feature>,
    /// Ranges of `features` (empty for a plain layer).
    times: Vec<TimeRange>,
    /// Whether the parts so far are time-based (none known before the first
    /// part with a feature).
    timed: Option<bool>,
    /// Features received, bad ones included.
    received: usize,
    dropped: u32,
    wire: usize,
    /// Of `mem`: the unused room of `features`.
    slack: usize,
    /// Bytes counted in `used`: features, their index entries, and the
    /// room the list has left over.
    mem: usize,
}

#[derive(Default)]
struct Slot {
    name: String,
    offered: bool,
    live: Option<Arc<Stored>>,
    pending: Option<Arc<Stored>>,
    last_applied: Option<Duration>,
    staged: Option<Staging>,
    /// Layers in parts whose commit came during init, in the order they
    /// came: each waits for `Loaded` and its own commit.
    waiting: VecDeque<Staging>,
}

impl Slot {
    fn mem(&self) -> usize {
        self.live.as_ref().map_or(0, |s| s.mem)
            + self.pending.as_ref().map_or(0, |s| s.mem)
            + self.staged.as_ref().map_or(0, |s| s.mem)
            + self.waiting.iter().map(|s| s.mem).sum::<usize>()
    }
}

#[derive(Default)]
struct Inner {
    slots: BTreeMap<(String, String), Slot>,
    /// Bytes of everything held: live, pending and staged.
    used: usize,
}

type Job = Box<dyn FnOnce() + Send>;

/// Plugin layers of all plugins.
pub struct Layers {
    inner: Mutex<Inner>,
    cache: Arc<Mutex<DrawListCache>>,
    pool: OnceLock<Option<SyncSender<Job>>>,
    budget_ms: AtomicU64,
    version: AtomicU64,
    data_max: AtomicUsize,
    night: AtomicBool,
    hooks: Hooks,
    /// The log's rate limit, per plugin, for lines about skipped fills.
    gates: Mutex<BTreeMap<String, LogGate>>,
    epoch: Instant,
}

impl Default for Layers {
    fn default() -> Self {
        Layers::new()
    }
}

impl Layers {
    pub fn new() -> Layers {
        Layers {
            inner: Mutex::new(Inner::default()),
            cache: Arc::new(Mutex::new(DrawListCache::new(CACHE_BYTES))),
            pool: OnceLock::new(),
            budget_ms: AtomicU64::new(TILE_BUDGET.as_millis() as u64),
            version: AtomicU64::new(1),
            data_max: AtomicUsize::new(DATA_BYTES),
            night: AtomicBool::new(false),
            hooks: Hooks::default(),
            gates: Mutex::new(BTreeMap::new()),
            epoch: Instant::now(),
        }
    }

    /// Write a line about `plugin` through the log's rate limit (the one the
    /// skipped-fill lines use): at most [`LOG_LINES_PER_SECOND`] a second,
    /// and one line saying how many were dropped when the second is over.
    pub(crate) fn log_limited(&self, plugin: &str, line: &str, log: &dyn Fn(&str)) {
        let admit = lock(&self.gates)
            .entry(plugin.to_string())
            .or_default()
            .admit(self.epoch.elapsed());
        if let Some(n) = admit.summary {
            log(&format!(
                "dhruva: plugin {plugin}: {n} log lines dropped (more than {LOG_LINES_PER_SECOND} a second)"
            ));
        }
        if admit.write {
            log(line);
        }
    }

    /// Test hook: every feature of a tile takes this much longer.
    pub fn set_feature_delay_us(&self, us: u64) {
        self.hooks.delay_us.store(us, Ordering::Relaxed);
    }

    /// Test hook: polygons drawn as an outline only, so far.
    /// Test hook: layer versions held in memory, and indexes made so far.
    pub fn versions(&self) -> (usize, usize) {
        (
            self.hooks.alive.load(Ordering::Relaxed),
            self.hooks.prepared.load(Ordering::Relaxed),
        )
    }

    /// S-52 symbols whose name the library does not know, drawn as a dot.
    pub fn symbol_fallbacks(&self) -> u64 {
        self.hooks.symbol_fallbacks.load(Ordering::Relaxed)
    }

    pub fn fills_skipped(&self) -> u64 {
        self.hooks.fills_skipped.load(Ordering::Relaxed)
    }

    pub fn set_night(&self, night: bool) {
        self.night.store(night, Ordering::Relaxed);
    }

    pub fn night(&self) -> bool {
        self.night.load(Ordering::Relaxed)
    }

    /// Test hook.
    pub fn set_budget_ms(&self, ms: u64) {
        self.budget_ms.store(ms, Ordering::Relaxed);
    }

    /// Test hook.
    pub fn set_data_cap(&self, bytes: usize) {
        self.data_max.store(bytes, Ordering::Relaxed);
    }

    /// Bytes held (live, waiting and being received), all plugins.
    pub fn used_bytes(&self) -> usize {
        lock(&self.inner).used
    }

    /// The layers a plugin offers (replaces its list). A layer it no longer
    /// offers, and anything half sent for a layer it never offered, goes.
    pub fn set_offered(&self, plugin: &str, offers: &[(String, String)]) {
        let mut g = lock(&self.inner);
        let gone: Vec<(String, String)> = g
            .slots
            .keys()
            .filter(|(p, l)| p == plugin && !offers.iter().any(|(id, _)| id == l))
            .cloned()
            .collect();
        for k in gone {
            if let Some(s) = g.slots.remove(&k) {
                g.used -= s.mem();
            }
        }
        for (id, name) in offers {
            let s = g.slots.entry((plugin.to_string(), id.clone())).or_default();
            s.offered = true;
            s.name = clip_text(name, MAX_LABEL_CHARS);
        }
    }

    /// Every offered layer: plugin, layer id, name.
    pub fn list(&self) -> Vec<(String, String, String)> {
        lock(&self.inner)
            .slots
            .iter()
            .filter(|(_, s)| s.offered)
            .map(|((p, l), s)| (p.clone(), l.clone(), s.name.clone()))
            .collect()
    }

    pub fn stats(&self, plugin: &str, layer: &str) -> Option<LayerStats> {
        let g = lock(&self.inner);
        let s = g.slots.get(&(plugin.to_string(), layer.to_string()))?;
        let live = s.live.as_ref()?;
        Some(LayerStats {
            features: live.features.len(),
            timed: !live.times.is_empty(),
            dropped: live.dropped,
            bytes: live.mem,
        })
    }

    pub fn is_offered(&self, plugin: &str, layer: &str) -> bool {
        lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))
            .is_some_and(|s| s.offered)
    }

    /// Whether a feature in any layer of `plugin` touches `view`, whatever
    /// its time and whether or not its layer is switched on. `None`: its
    /// layers hold no feature.
    pub(crate) fn in_view(&self, plugin: &str, view: &ViewBox) -> Option<bool> {
        let live: Vec<Arc<Stored>> = lock(&self.inner)
            .slots
            .iter()
            .filter(|((p, _), _)| p == plugin)
            .filter_map(|(_, s)| s.live.clone())
            .collect();
        let mut any = false;
        for layer in &live {
            let Some(all) = layer.all else {
                continue;
            };
            any = true;
            if all.touches(view) && layer.boxes.iter().any(|b| b.touches(view)) {
                return Some(true);
            }
        }
        any.then_some(false)
    }

    /// The box round every feature of an offered layer, whatever its time.
    /// `None`: not there, or no feature.
    pub(crate) fn bounds(&self, plugin: &str, layer: &str) -> Option<Bounds> {
        let live = lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))
            .filter(|s| s.offered)?
            .live
            .clone()?;
        ViewBox::bounds(&live.boxes)
    }

    /// The distinct `from` times of a time-based layer (at most
    /// [`MAX_TIME_STEPS`], sorted): what the time bar steps through. Empty
    /// for a plain layer or one that is not there.
    pub fn times(&self, plugin: &str, layer: &str) -> Vec<i64> {
        lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))
            .and_then(|s| s.live.as_ref())
            .map(|l| l.steps.clone())
            .unwrap_or_default()
    }

    /// Whether the layer is time-based, and which shown set `at_ms` falls
    /// in (equal numbers show the same features). `(false, 0)` for a plain
    /// layer or one that is not there.
    pub fn time_state(&self, plugin: &str, layer: &str, at_ms: i64) -> (bool, u32) {
        let live = lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))
            .and_then(|s| s.live.clone());
        live.map_or((false, 0), |l| (!l.times.is_empty(), l.time_state(at_ms)))
    }

    /// Of the features of a layer shown at `at_ms` whose id is in `ids`,
    /// the one nearest to `at` within `radius_px` at `zoom`: how far it is,
    /// in pixels, and its id. An area tapped inside, away from its edge, is
    /// as far as the radius, so a line or a point across it wins.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn nearest(
        &self,
        plugin: &str,
        layer: &str,
        ids: &HashSet<&str>,
        at: Geo,
        zoom: f64,
        radius_px: f64,
        at_ms: i64,
    ) -> Option<(f64, String)> {
        let stored = lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))?
            .live
            .clone()?;
        let tap = Tap::new(at, zoom, radius_px);
        let mut best: Option<(f64, &str)> = None;
        for (i, f) in stored.features.iter().enumerate() {
            let Some(id) = f.id.as_deref().filter(|id| ids.contains(id)) else {
                continue;
            };
            if !stored.shows(i, at_ms) {
                continue;
            }
            if let Some(d) = tap.distance(&f.geometry)
                && best.is_none_or(|(b, _)| d < b)
            {
                best = Some((d, id));
            }
        }
        best.map(|(d, id)| (d, id.to_string()))
    }

    /// When the point of a time-based layer near `at` is shown: the start
    /// of its range. Every time counts. A point whose range the next one's
    /// follows on from (no moment between them) is a way to it: a tap near
    /// the straight way gives the nearer one's time, unless more than one
    /// point starts then. Of all at most 4 px farther than the nearest one
    /// within `radius_px`, the one whose time is closest to `at_ms`. Lines,
    /// areas, texts and plain layers have none.
    pub(crate) fn time_near(
        &self,
        plugin: &str,
        layer: &str,
        at: Geo,
        zoom: f64,
        radius_px: f64,
        at_ms: i64,
    ) -> Option<TimeHit> {
        let stored = lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))?
            .live
            .clone()?;
        let tap = Tap::new(at, zoom, radius_px);
        let points = || {
            let timed = stored.features.iter().zip(&stored.times);
            timed.filter_map(|(f, t)| match &f.geometry {
                Geometry::Point { at, .. } => Some((*at, t)),
                _ => None,
            })
        };
        // The point that starts at each moment; None where several do.
        let mut starts: BTreeMap<i64, Option<(usize, LatLon)>> = BTreeMap::new();
        for (i, (p, t)) in points().enumerate() {
            starts
                .entry(t.from_ms)
                .and_modify(|one| *one = None)
                .or_insert(Some((i, p)));
        }
        // With each, the ends of its way; a point's twice.
        let mut hits: Vec<(f64, i64, [LatLon; 2])> = Vec::new();
        for (i, (p, t)) in points().enumerate() {
            if let Some(d) = tap.place(p) {
                hits.push((d, t.from_ms, [p, p]));
            }
            let next = [t.to_ms, t.to_ms.saturating_add(1)]
                .into_iter()
                // Not itself, where its range is one moment.
                .find_map(|m| {
                    let one = starts.get(&m)?;
                    (one.map(|o| o.0) != Some(i)).then_some((m, *one))
                });
            if let Some((from_ms, Some((_, q)))) = next
                && let Some((d, nearer_q)) = tap.way(p, q)
            {
                let time = if nearer_q { from_ms } else { t.from_ms };
                hits.push((d, time, [p, q]));
            }
        }
        let nearest = hits.iter().map(|h| h.0).fold(f64::INFINITY, f64::min);
        hits.into_iter()
            .filter(|h| h.0 <= nearest + SAME_PX)
            .min_by(|a, b| {
                let off = |h: &(f64, i64, [LatLon; 2])| h.1.abs_diff(at_ms);
                off(a).cmp(&off(b)).then(a.0.total_cmp(&b.0))
            })
            .map(|h| TimeHit {
                nearest_px: nearest,
                time_ms: h.1,
                ends: h.2,
            })
    }

    /// Whether the tap of `hit` is another line's: a feature of a layer shown
    /// at `at_ms` whose id is in `ids` is drawn more than 4 px nearer to `at`,
    /// and what has its id does not pass within 4 px of both ends of the hit.
    /// Where it does, the boat runs along it: at a bend the straight way
    /// between two places is far from the line they are on.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn nearer_line(
        &self,
        plugin: &str,
        layer: &str,
        ids: &HashSet<&str>,
        at: Geo,
        zoom: f64,
        radius_px: f64,
        at_ms: i64,
        hit: &TimeHit,
    ) -> bool {
        let Some(stored) = lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))
            .and_then(|s| s.live.clone())
        else {
            return false;
        };
        let tap = Tap::new(at, zoom, radius_px);
        let shown = || {
            let all = stored.features.iter().enumerate();
            all.filter(|(i, _)| stored.shows(*i, at_ms))
                .filter_map(|(_, f)| {
                    let id = f.id.as_deref().filter(|id| ids.contains(id))?;
                    Some((id, &f.geometry))
                })
        };
        let runs_along = |row: &str| {
            hit.ends.iter().all(|end| {
                let end = Geo {
                    lat: end.lat_deg,
                    lon: end.lon_deg,
                };
                let close = Tap::new(end, zoom, SAME_PX);
                shown().any(|(id, g)| id == row && close.distance(g).is_some())
            })
        };
        shown().any(|(id, g)| {
            let near = tap.distance(g);
            near.is_some_and(|d| d + SAME_PX < hit.nearest_px) && !runs_along(id)
        })
    }

    /// Make the index and the crossing counts on a worker, now, so a tile
    /// never waits for them. If the queue is full the first tile does it.
    fn prebuild(&self, stored: &Arc<Stored>) {
        let Some(pool) = self.pool() else {
            return;
        };
        // A weak hold: a version replaced while the job waits is gone, and
        // is not kept alive (or made) for it.
        let weak = Arc::downgrade(stored);
        let _ = pool.try_send(Box::new(move || {
            let Some(st) = weak.upgrade() else {
                return;
            };
            let _ = catch_unwind(AssertUnwindSafe(|| {
                st.prepared();
            }));
        }));
    }

    /// Test hook: the bytes the layer's index is charged and the bytes it
    /// holds (made first if it is not there yet).
    pub fn index_probe(&self, plugin: &str, layer: &str) -> Option<(usize, usize)> {
        let st = lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))?
            .live
            .clone()?;
        let prepared = st.prepared();
        let charged = st.features.iter().map(index_entries).sum::<usize>() * INDEX_ENTRY_BYTES;
        Some((charged, prepared.index.held_bytes()))
    }

    fn new_stored(
        &self,
        features: Vec<Feature>,
        times: Vec<TimeRange>,
        dropped: u32,
        mem: usize,
    ) -> Arc<Stored> {
        self.hooks.alive.fetch_add(1, Ordering::Relaxed);
        let boxes: Vec<ViewBox> = features.iter().filter_map(box_of).collect();
        Arc::new(Stored {
            all: boxes.iter().copied().reduce(ViewBox::with),
            boxes,
            version: self.version.fetch_add(1, Ordering::Relaxed),
            steps: time_steps(&times),
            edges: OnceLock::new(),
            features,
            times,
            mem,
            dropped,
            prepared: OnceLock::new(),
            slow: Mutex::new(Vec::new()),
            skipped: Mutex::new(Vec::new()),
            hooks: self.hooks.clone(),
        })
    }

    fn slot_for<'a>(
        g: &'a mut Inner,
        plugin: &str,
        layer: &str,
    ) -> Result<&'a mut Slot, LayerError> {
        let key = (plugin.to_string(), layer.to_string());
        if !g.slots.contains_key(&key) {
            // Parts may arrive before the offers are known (during init).
            let mine = g.slots.keys().filter(|(p, _)| p == plugin).count();
            if mine >= MAX_OFFER_ITEMS {
                return Err(LayerError::Order("too many layers"));
            }
        }
        Ok(g.slots.entry(key).or_default())
    }

    /// Drop what is being received for a layer.
    fn free_staging(g: &mut Inner, key: &(String, String)) {
        if let Some(s) = g.slots.get_mut(key)
            && let Some(st) = s.staged.take()
        {
            g.used -= st.mem;
        }
    }

    /// One part of a layer in parts. Part 0 starts the layer over.
    pub fn part(
        &self,
        plugin: &str,
        layer: &str,
        seq: u32,
        features: Vec<Feature>,
        times: Vec<TimeRange>,
    ) -> Result<Outcome, LayerError> {
        check_times_match(features.len(), times.len())?;
        let mut g = lock(&self.inner);
        let key = (plugin.to_string(), layer.to_string());
        let max = self.data_max.load(Ordering::Relaxed);
        Self::slot_for(&mut g, plugin, layer)?;
        if seq == 0 {
            Self::free_staging(&mut g, &key);
            if let Some(s) = g.slots.get_mut(&key) {
                s.staged = Some(Staging::default());
            }
        } else {
            let ok = g
                .slots
                .get(&key)
                .and_then(|s| s.staged.as_ref())
                .is_some_and(|st| st.next_seq == seq);
            if !ok {
                Self::free_staging(&mut g, &key);
                return Err(LayerError::Order("parts of a layer must come in order"));
            }
        }
        let wire = postcard::experimental::serialized_size(&features)
            .unwrap_or(usize::MAX)
            .saturating_add(postcard::experimental::serialized_size(&times).unwrap_or(usize::MAX));
        let received = features.len();
        let timed = !times.is_empty();
        let (kept, kept_times, dropped, mem) =
            clean_all(features, times, &self.hooks.symbol_fallbacks);
        let mixed = {
            let st = g
                .slots
                .get_mut(&key)
                .and_then(|s| s.staged.as_mut())
                .expect("staging was just made or checked");
            if received == 0 {
                false
            } else {
                match st.timed {
                    None => {
                        st.timed = Some(timed);
                        false
                    }
                    Some(t) => t != timed,
                }
            }
        };
        if mixed {
            Self::free_staging(&mut g, &key);
            return Err(LayerError::Order(
                "the parts of a layer must be all plain or all time-based",
            ));
        }
        let over = {
            let st = g
                .slots
                .get_mut(&key)
                .and_then(|s| s.staged.as_mut())
                .expect("staging was just made or checked");
            st.wire = st.wire.saturating_add(wire);
            st.received += received;
            st.wire > MAX_LAYER_BYTES || st.received > MAX_FEATURES
        };
        if over {
            Self::free_staging(&mut g, &key);
            return Err(LayerError::TooLarge);
        }
        if g.used.saturating_add(mem) > max {
            Self::free_staging(&mut g, &key);
            return Err(LayerError::Budget);
        }
        let mut grown = mem;
        if let Some(st) = g.slots.get_mut(&key).and_then(|s| s.staged.as_mut()) {
            st.features.reserve(kept.len());
            st.features.extend(kept);
            st.times.reserve(kept_times.len());
            st.times.extend(kept_times);
            st.dropped = st.dropped.saturating_add(dropped);
            st.next_seq += 1;
            // The room left over counts too: capacity, not length.
            let slack = (st.features.capacity() - st.features.len()) * size_of::<Feature>()
                + (st.times.capacity() - st.times.len()) * size_of::<TimeRange>();
            grown = mem + slack;
            let before = st.mem;
            st.mem = st.mem - st.slack + grown;
            st.slack = slack;
            grown = st.mem - before;
        }
        g.used += grown;
        if g.used > max {
            Self::free_staging(&mut g, &key);
            return Err(LayerError::Budget);
        }
        Ok(Outcome::Held)
    }

    /// The end of a layer in parts: `parts` is how many were sent.
    pub fn commit(
        &self,
        plugin: &str,
        layer: &str,
        parts: u32,
        now: Duration,
    ) -> Result<Outcome, LayerError> {
        let mut g = lock(&self.inner);
        let key = (plugin.to_string(), layer.to_string());
        // What was parked during init comes first, in the order it came.
        let st = g
            .slots
            .get_mut(&key)
            .and_then(|s| s.waiting.pop_front().or_else(|| s.staged.take()));
        let Some(st) = st else {
            return Err(LayerError::Order("no parts were sent for that layer"));
        };
        g.used -= st.mem;
        if st.next_seq != parts {
            return Err(LayerError::Order("the number of parts is wrong"));
        }
        let (mut features, mut times, dropped, received) =
            (st.features, st.times, st.dropped, st.received);
        features.shrink_to_fit();
        times.shrink_to_fit();
        self.finish(&mut g, &key, features, times, dropped, received, now)
    }

    /// The commit of a layer in parts came during init: what was staged
    /// waits, in order, for its commit to be applied at `Loaded`.
    pub fn park(&self, plugin: &str, layer: &str, parts: u32) -> Result<(), LayerError> {
        let mut g = lock(&self.inner);
        let key = (plugin.to_string(), layer.to_string());
        let st = g.slots.get_mut(&key).and_then(|s| s.staged.take());
        let Some(st) = st else {
            return Err(LayerError::Order("no parts were sent for that layer"));
        };
        if st.next_seq != parts {
            g.used -= st.mem;
            return Err(LayerError::Order("the number of parts is wrong"));
        }
        if let Some(s) = g.slots.get_mut(&key) {
            s.waiting.push_back(st);
        }
        Ok(())
    }

    /// A whole layer in one message.
    pub fn set(
        &self,
        plugin: &str,
        layer: &str,
        features: Vec<Feature>,
        times: Vec<TimeRange>,
        now: Duration,
    ) -> Result<Outcome, LayerError> {
        check_times_match(features.len(), times.len())?;
        let mut g = lock(&self.inner);
        let key = (plugin.to_string(), layer.to_string());
        Self::slot_for(&mut g, plugin, layer)?;
        // Parts being received are not touched: they are another layer's
        // data, committed on their own (a held `set` replayed at `Loaded`
        // must not take what came after it).
        let received = features.len();
        let (kept, kept_times, dropped, _) =
            clean_all(features, times, &self.hooks.symbol_fallbacks);
        self.finish(&mut g, &key, kept, kept_times, dropped, received, now)
    }

    /// Checked features become the layer, now or when the second is over.
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        g: &mut Inner,
        key: &(String, String),
        features: Vec<Feature>,
        times: Vec<TimeRange>,
        dropped: u32,
        received: usize,
        now: Duration,
    ) -> Result<Outcome, LayerError> {
        if received > 0 && u64::from(dropped) * 2 > received as u64 {
            return Err(LayerError::MostlyBad);
        }
        let mem: usize =
            features.iter().map(feature_mem).sum::<usize>() + times.len() * TIMED_EXTRA_BYTES;
        let max = self.data_max.load(Ordering::Relaxed);
        let used = g.used;
        let slot = g
            .slots
            .get_mut(key)
            .ok_or(LayerError::Order("no such layer"))?;
        let now_ok = slot
            .last_applied
            .is_none_or(|t| now.saturating_sub(t) >= MIN_GAP);
        let pending = slot.pending.as_ref().map_or(0, |s| s.mem);
        let freed = pending
            + if now_ok {
                slot.live.as_ref().map_or(0, |s| s.mem)
            } else {
                0
            };
        if used - freed + mem > max {
            return Err(LayerError::Budget);
        }
        let stored = self.new_stored(features, times, dropped, mem);
        let outcome = if now_ok {
            slot.pending = None;
            self.prebuild(&stored);
            slot.live = Some(stored);
            slot.last_applied = Some(now);
            Outcome::Changed { dropped }
        } else {
            slot.pending = Some(stored);
            Outcome::Held
        };
        g.used = used - freed + mem;
        Ok(outcome)
    }

    /// Remove a layer's data. True if the app saw one.
    pub fn remove(&self, plugin: &str, layer: &str) -> bool {
        let mut g = lock(&self.inner);
        let key = (plugin.to_string(), layer.to_string());
        let Some(s) = g.slots.get_mut(&key) else {
            return false;
        };
        let had = s.live.is_some();
        let freed = s.live.as_ref().map_or(0, |x| x.mem) + s.pending.as_ref().map_or(0, |x| x.mem);
        s.live = None;
        s.pending = None;
        g.used -= freed;
        had
    }

    /// The layers whose held update is due: each is applied now.
    pub fn due(&self, now: Duration) -> Vec<(String, String)> {
        let mut g = lock(&self.inner);
        let mut applied = Vec::new();
        let mut freed = 0;
        for (k, s) in g.slots.iter_mut() {
            let due = s
                .last_applied
                .is_none_or(|t| now.saturating_sub(t) >= MIN_GAP);
            if due && let Some(p) = s.pending.take() {
                freed += s.live.as_ref().map_or(0, |l| l.mem);
                self.prebuild(&p);
                s.live = Some(p);
                s.last_applied = Some(now);
                applied.push(k.clone());
            }
        }
        g.used -= freed;
        applied
    }

    /// When the next held update is due.
    pub fn next_due(&self) -> Option<Duration> {
        lock(&self.inner)
            .slots
            .values()
            .filter(|s| s.pending.is_some())
            .filter_map(|s| s.last_applied.map(|t| t + MIN_GAP))
            .min()
    }

    /// The plugin stopped running: what it was in the middle of goes. What
    /// the app already sees stays (marked stopped by the caller).
    pub fn stop_plugin(&self, plugin: &str) {
        let mut g = lock(&self.inner);
        let mut freed = 0;
        for ((p, _), s) in g.slots.iter_mut() {
            if p == plugin {
                freed += s.staged.take().map_or(0, |st| st.mem);
                freed += s.waiting.drain(..).map(|st| st.mem).sum::<usize>();
                freed += s.pending.take().map_or(0, |st| st.mem);
            }
        }
        g.used -= freed;
    }

    /// Everything of a plugin goes (off, removed, updated). The layers the
    /// app saw are returned so it can be told.
    pub fn clear_plugin(&self, plugin: &str) -> Vec<String> {
        let mut g = lock(&self.inner);
        let keys: Vec<(String, String)> = g
            .slots
            .keys()
            .filter(|(p, _)| p == plugin)
            .cloned()
            .collect();
        let mut seen = Vec::new();
        for k in keys {
            if let Some(s) = g.slots.remove(&k) {
                g.used -= s.mem();
                if s.offered {
                    seen.push(k.1);
                }
            }
        }
        seen
    }

    // ------------------------------------------------------------ tiles

    fn pool(&self) -> Option<&SyncSender<Job>> {
        self.pool
            .get_or_init(|| {
                let (tx, rx) = sync_channel::<Job>(QUEUE_MAX);
                let rx = Arc::new(Mutex::new(rx));
                for i in 0..WORKERS {
                    let rx: Arc<Mutex<Receiver<Job>>> = rx.clone();
                    let spawned = std::thread::Builder::new()
                        .name(format!("dhruva-plugin-tile-{i}"))
                        .spawn(move || {
                            loop {
                                // The lock is held only while waiting for a job.
                                let job = lock(&rx).recv();
                                match job {
                                    Ok(j) => j(),
                                    Err(_) => return,
                                }
                            }
                        });
                    if spawned.is_err() && i == 0 {
                        return None;
                    }
                }
                Some(tx)
            })
            .as_ref()
    }

    /// Run `job` on the tile workers. `false`: the queue is full (or there
    /// are no workers) and the job was not taken.
    pub(crate) fn submit(&self, job: Box<dyn FnOnce() + Send>) -> bool {
        match self.pool() {
            Some(p) => p.try_send(job).is_ok(),
            None => false,
        }
    }

    /// The time one tile may take.
    pub(crate) fn budget(&self) -> Duration {
        Duration::from_millis(self.budget_ms.load(Ordering::Relaxed))
    }

    /// Entries of the draw-list cache. Test hook.
    #[doc(hidden)]
    pub fn cache_entries(&self) -> usize {
        lock(&self.cache).len()
    }

    /// One tile of a layer: a `DDL3` draw list whose colour ids index
    /// [`dhruva_s52::plugin_palette`]; `None` if there is nothing in the
    /// tile, the layer is not there, the pool is busy, or the tile took
    /// longer than its budget. `log` gets a line for the last of those.
    #[allow(clippy::too_many_arguments)]
    pub fn tile(
        &self,
        plugin: &str,
        layer: &str,
        tile: TileId,
        px_per_mm: f32,
        night: bool,
        opacity: f32,
        at_ms: i64,
        log: &dyn Fn(&str),
    ) -> Option<Arc<Vec<u8>>> {
        let stored = lock(&self.inner)
            .slots
            .get(&(plugin.to_string(), layer.to_string()))?
            .live
            .clone()?;
        // A time-based layer's tile depends on which features are shown at
        // the chart time: the number of range edges passed says it, so the
        // same tile is not built twice for two times between the same edges.
        let state = stored.time_state(at_ms);
        let key = CacheKey {
            tile,
            settings_hash: u64::from(night)
                | (u64::from(opacity.to_bits()) << 1)
                | (u64::from(state) << 34),
            px_per_mm_bits: ppm(px_per_mm).to_bits(),
            generation: stored.version,
            band: CacheKey::ALL_BANDS,
        };
        if let Some(hit) = lock(&self.cache).get(&key) {
            return (!hit.is_empty()).then_some(hit);
        }
        let budget = Duration::from_millis(self.budget_ms.load(Ordering::Relaxed));
        let (tx, rx) = channel::<Result<Arc<Vec<u8>>, Over>>();
        let hooks = self.hooks.clone();
        let cache = self.cache.clone();
        let job_stored = stored.clone();
        let job: Job = Box::new(move || {
            let stored = job_stored;
            let built = catch_unwind(AssertUnwindSafe(|| {
                build_tile(
                    &stored,
                    tile,
                    f64::from(ppm(px_per_mm)),
                    night,
                    opacity,
                    at_ms,
                    budget,
                    &hooks,
                )
            }));
            let out = match built {
                Ok(Ok(bytes)) => {
                    let bytes = Arc::new(bytes);
                    lock(&cache).insert(key, bytes.clone());
                    Ok(bytes)
                }
                // Too big stays too big: remembered as an empty tile.
                Ok(Err(Over::Size)) => {
                    lock(&cache).insert(key, Arc::new(Vec::new()));
                    Err(Over::Size)
                }
                // Over budget, or a panic: no list, nothing cached.
                _ => Err(Over::Time),
            };
            let _ = tx.send(out);
        });
        let pool = self.pool()?;
        match pool.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                log(&format!(
                    "dhruva: plugin {plugin}: layer {layer}: tile {}/{}/{} skipped, tiling is busy",
                    tile.z, tile.x, tile.y
                ));
                return None;
            }
        }
        let result = match rx.recv_timeout(budget + Duration::from_secs(2)) {
            Ok(Ok(bytes)) => (!bytes.is_empty()).then_some(bytes),
            Ok(Err(Over::Size)) => {
                log(&format!(
                    "dhruva: plugin {plugin}: layer {layer}: tile {}/{}/{} left out, its drawing is too large",
                    tile.z, tile.x, tile.y
                ));
                None
            }
            Ok(Err(Over::Time)) | Err(_) => {
                log(&format!(
                    "dhruva: plugin {plugin}: layer {layer}: tile {}/{}/{} left out, it took over {} ms",
                    tile.z,
                    tile.x,
                    tile.y,
                    budget.as_millis()
                ));
                None
            }
        };
        // At most as many lines a second as a plugin's own log: a layer
        // sent again every second must not flood it.
        for (i, why) in stored.take_unsaid() {
            let admit = lock(&self.gates)
                .entry(plugin.to_string())
                .or_default()
                .admit(self.epoch.elapsed());
            if let Some(n) = admit.summary {
                log(&format!(
                    "dhruva: plugin {plugin}: {n} log lines dropped (more than {} a second)",
                    LOG_LINES_PER_SECOND
                ));
            }
            if admit.write {
                log(&format!(
                    "dhruva: plugin {plugin}: layer {layer}: polygon {i} not filled, drawn as an outline: {}",
                    why_text(why)
                ));
            }
        }
        result
    }
}

/// The density a list is built with: a bad value is the app's default, and
/// it is kept within the chart builder's range.
fn ppm(v: f32) -> f32 {
    let v = if v.is_finite() && v > 0.0 {
        v
    } else {
        LOGICAL_PX_PER_MM
    };
    v.clamp(0.5, 50.0)
}

// ---------------------------------------------------------------- index

/// Which features may touch each zoom-8 tile.
struct Index {
    /// (tile number, feature), sorted, exactly sized.
    entries: Vec<(u32, u32)>,
    big: Vec<u32>,
}

/// What is worked out about a layer once, off the tile deadline.
struct Prepared {
    index: Index,
    /// Polygons with too many self-crossings to fill, sorted.
    no_fill: Vec<u32>,
    /// Polygons whose crossings could not be counted whole: each tile
    /// counts again on the part of the ring it draws. Sorted.
    unknown: Vec<u32>,
}

impl Prepared {
    fn build(features: &[Feature]) -> Prepared {
        let (mut no_fill, mut unknown) = (Vec::new(), Vec::new());
        for (i, f) in features.iter().enumerate() {
            if let Geometry::Polygon {
                points, fill_alpha, ..
            } = &f.geometry
                && *fill_alpha > 0
            {
                match crossing_state(&project(points, INDEX_ZOOM)) {
                    Crossing::Crossed => no_fill.push(i as u32),
                    Crossing::Unknown => unknown.push(i as u32),
                    Crossing::Clear => {}
                }
            }
        }
        Prepared {
            index: Index::build(features),
            no_fill,
            unknown,
        }
    }
}

/// The test allowance for the ring a tile draws (at most 10,000 vertices,
/// so about 4 million tests): more than at commit, where every polygon of
/// the layer pays it, because a detailed coast in a big zone is dense in
/// the grid of its whole bbox.
const TILE_TESTS_PER_VERTEX: usize = 400;

/// What `crossing_state` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Crossing {
    Crossed,
    Clear,
    Unknown,
}

/// Why a polygon was left without its fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    Crossings,
    Slow,
    TooManyPoints,
}

fn why_text(w: Why) -> &'static str {
    match w {
        Why::Crossings => "its edges cross too often",
        Why::Slow => "fill too slow",
        Why::TooManyPoints => "too many points to fill",
    }
}

/// Whether a polygon is filled in a tile.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fill {
    Yes,
    /// Count the crossings of the ring as drawn in this tile first.
    Check,
    No,
}

/// Self-crossings counted before a ring is called too crossed to fill.
const MAX_CROSSINGS: usize = 2000;

/// Does the closed ring cross itself more than `MAX_CROSSINGS` times?
/// `Unknown` is for a ring too costly to tell (the test allowance ran out):
/// that is not a no. A grid of
/// about n cells: each edge goes in the cells it passes, and only edges in
/// one cell are tested against each other. Stops at the limit, and after a
/// number of tests in proportion to n.
fn crossing_state(ring: &[[f64; 2]]) -> Crossing {
    crossing_state_max(ring, MAX_CROSSINGS, 50)
}

/// `crossing_state` with the number of crossings allowed chosen: 0 asks
/// whether the ring is simple.
fn crossing_state_max(
    ring: &[[f64; 2]],
    max_crossings: usize,
    tests_per_vertex: usize,
) -> Crossing {
    let n = ring.len();
    if n < 4 {
        return Crossing::Clear;
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in ring {
        x0 = x0.min(p[0]);
        x1 = x1.max(p[0]);
        y0 = y0.min(p[1]);
        y1 = y1.max(p[1]);
    }
    if ![x0, x1, y0, y1].iter().all(|v| v.is_finite()) {
        return Crossing::Crossed;
    }
    let g = ((n as f64).sqrt().ceil() as usize).clamp(1, 512);
    let cw = ((x1 - x0) / g as f64).max(1e-9);
    let ch = ((y1 - y0) / g as f64).max(1e-9);
    let col = |x: f64| (((x - x0) / cw).floor().max(0.0) as usize).min(g - 1);
    let row = |y: f64| (((y - y0) / ch).floor().max(0.0) as usize).min(g - 1);
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); g * g];
    for e in 0..n {
        let (mut a, mut b) = (ring[e], ring[(e + 1) % n]);
        if a[0] > b[0] {
            std::mem::swap(&mut a, &mut b);
        }
        let dx = b[0] - a[0];
        for c in col(a[0])..=col(b[0]) {
            let (lo, hi) = (
                a[0].max(x0 + c as f64 * cw),
                b[0].min(x0 + (c + 1) as f64 * cw),
            );
            let at = |x: f64| {
                if dx > 0.0 {
                    a[1] + (b[1] - a[1]) * (x - a[0]) / dx
                } else {
                    a[1]
                }
            };
            let (ya, yb) = if dx > 0.0 {
                (at(lo), at(hi))
            } else {
                (a[1], b[1])
            };
            for r in row(ya.min(yb))..=row(ya.max(yb)) {
                cells[r * g + c].push(e as u32);
            }
        }
    }
    let side = |a: [f64; 2], b: [f64; 2], p: [f64; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let mut tests = 0usize;
    let max_tests = tests_per_vertex * n + 10_000;
    let mut found: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
    for cell in &cells {
        for (k, &a) in cell.iter().enumerate() {
            for &b in &cell[k + 1..] {
                let (a, b) = (a.min(b), a.max(b));
                if b == a + 1 || (a == 0 && b as usize == n - 1) {
                    continue;
                }
                tests += 1;
                if tests > max_tests {
                    return Crossing::Unknown;
                }
                let (p, q) = (ring[a as usize], ring[(a as usize + 1) % n]);
                let (r, s) = (ring[b as usize], ring[(b as usize + 1) % n]);
                let (d1, d2) = (side(p, q, r), side(p, q, s));
                let (d3, d4) = (side(r, s, p), side(r, s, q));
                if d1 * d2 < 0.0
                    && d3 * d4 < 0.0
                    && found.insert((a, b))
                    && found.len() > max_crossings
                {
                    return Crossing::Crossed;
                }
            }
        }
    }
    Crossing::Clear
}

/// World pixel coordinates of a feature's points at `z`, longitude
/// unwrapped: a jump of more than 180° between two points is the line
/// crossing ±180°, so the points go on from the far side.
fn project(points: &[LatLon], z: u8) -> Vec<[f64; 2]> {
    let mut out = Vec::with_capacity(points.len());
    let mut shift = 0.0;
    let mut prev: Option<f64> = None;
    for p in points {
        if let Some(q) = prev {
            let d = p.lon_deg - q;
            if d > 180.0 {
                shift -= 360.0;
            } else if d < -180.0 {
                shift += 360.0;
            }
        }
        prev = Some(p.lon_deg);
        let (x, y) = lonlat_to_world_px(
            Geo {
                lat: p.lat_deg,
                lon: p.lon_deg + shift,
            },
            z,
        );
        out.push([x, y]);
    }
    out
}

/// How far `p` is from a point, a line or (`closed`) the edge of a ring.
fn distance_to(points: &[[f64; 2]], closed: bool, p: [f64; 2]) -> f64 {
    let from_segment = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
    };
    if let [a] = points {
        return from_segment(*a, *a);
    }
    let edge = match (closed, points.first(), points.last()) {
        (true, Some(&a), Some(&b)) => from_segment(b, a),
        _ => f64::INFINITY,
    };
    points
        .windows(2)
        .map(|w| from_segment(w[0], w[1]))
        .fold(edge, f64::min)
}

/// Whether `p` is inside the ring (even-odd).
fn inside(ring: &[[f64; 2]], p: [f64; 2]) -> bool {
    let Some(&last) = ring.last() else {
        return false;
    };
    let mut a = last;
    let mut within = false;
    for &b in ring {
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            within = !within;
        }
        a = b;
    }
    within
}

fn points_of(g: &Geometry) -> std::slice::Iter<'_, LatLon> {
    match g {
        Geometry::Polyline { points, .. } | Geometry::Polygon { points, .. } => points.iter(),
        Geometry::Point { .. } | Geometry::Text { .. } => [].iter(),
    }
}

fn anchor_of(g: &Geometry) -> Option<&LatLon> {
    match g {
        Geometry::Point { at, .. } | Geometry::Text { at, .. } => Some(at),
        _ => None,
    }
}

/// A tap on the chart, in pixels at its zoom.
struct Tap {
    x: f64,
    y: f64,
    radius: f64,
    scale: f64,
    /// The width of the world.
    world: f64,
}

impl Tap {
    fn new(at: Geo, zoom: f64, radius: f64) -> Tap {
        // The world at zoom 0 is 256 px wide.
        let scale = zoom.exp2();
        let (x, y) = lonlat_to_world_px(at, 0);
        Tap {
            x: x * scale,
            y: y * scale,
            radius,
            scale,
            world: 256.0 * scale,
        }
    }

    /// How far a shape is from the tap, if within its radius. An area
    /// tapped inside, away from its edge, is as far as the radius.
    fn distance(&self, g: &Geometry) -> Option<f64> {
        let points = match anchor_of(g) {
            Some(a) => self.pixels(std::slice::from_ref(a)),
            None => self.pixels(&points_of(g).copied().collect::<Vec<_>>()),
        };
        let area = matches!(g, Geometry::Polygon { .. });
        self.reach(&points, area).map(|r| r.0)
    }

    /// How far a place is from the tap, if within its radius.
    fn place(&self, at: LatLon) -> Option<f64> {
        self.reach(&self.pixels(&[at]), false).map(|r| r.0)
    }

    /// As [`Tap::distance`] of a line from `a` to `b`, and whether `b` is
    /// the nearer end.
    fn way(&self, a: LatLon, b: LatLon) -> Option<(f64, bool)> {
        let points = self.pixels(&[a, b]);
        let (d, tap) = self.reach(&points, false)?;
        let off = |p: [f64; 2]| (p[0] - tap[0]).hypot(p[1] - tap[1]);
        Some((d, off(points[1]) < off(points[0])))
    }

    /// `points` on the tap's pixels, a line's the short way round.
    fn pixels(&self, points: &[LatLon]) -> Vec<[f64; 2]> {
        let world = project(points, 0);
        world
            .iter()
            .map(|p| [p[0] * self.scale, p[1] * self.scale])
            .collect()
    }

    /// The distance of a shape within the radius, and the copy of the tap
    /// it is from.
    fn reach(&self, points: &[[f64; 2]], area: bool) -> Option<(f64, [f64; 2])> {
        // The tap in each copy of the world the shape reaches.
        let (west, east) = points
            .iter()
            .fold((f64::MAX, f64::MIN), |(w, e), p| (w.min(p[0]), e.max(p[0])));
        let first = ((west - self.radius - self.x) / self.world).ceil() as i64;
        let last = ((east + self.radius - self.x) / self.world).floor() as i64;
        let mut best: Option<(f64, [f64; 2])> = None;
        for k in first..=last {
            let tap = [self.x + k as f64 * self.world, self.y];
            let mut d = distance_to(points, area, tap);
            if area && d > self.radius && inside(points, tap) {
                d = self.radius;
            }
            if d <= self.radius && best.is_none_or(|b| d < b.0) {
                best = Some((d, tap));
            }
        }
        best
    }
}

/// The box of a feature. A point or a text is its anchor: none has a
/// radius of its own on the ground.
fn box_of(f: &Feature) -> Option<ViewBox> {
    let at = |p: &LatLon| (p.lat_deg, p.lon_deg);
    match anchor_of(&f.geometry) {
        Some(a) => ViewBox::around([at(a)]),
        None => ViewBox::around(points_of(&f.geometry).map(at)),
    }
}

/// The zoom-8 tiles a feature's box covers: columns `c0..=c1` (before
/// wrapping) and rows `r0..=r1`.
fn cell_range(f: &Feature) -> Option<(i64, i64, i64, i64)> {
    let pts: Vec<LatLon> = match anchor_of(&f.geometry) {
        Some(a) => vec![*a],
        None => points_of(&f.geometry).copied().collect(),
    };
    if pts.is_empty() {
        return None;
    }
    let w = project(&pts, INDEX_ZOOM);
    let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for p in &w {
        x0 = x0.min(p[0]);
        x1 = x1.max(p[0]);
        y0 = y0.min(p[1]);
        y1 = y1.max(p[1]);
    }
    let last = (1i64 << INDEX_ZOOM) - 1;
    let c0 = (x0 / 256.0).floor() as i64;
    let c1 = (x1 / 256.0).floor() as i64;
    let r0 = ((y0 / 256.0).floor() as i64).clamp(0, last);
    let r1 = ((y1 / 256.0).floor() as i64).clamp(0, last);
    Some((c0, c1, r0, r1))
}

/// How many index entries a feature makes: one per tile it covers, or one
/// in the list every tile checks if that is too many.
fn index_entries(f: &Feature) -> usize {
    let Some((c0, c1, r0, r1)) = cell_range(f) else {
        return 0;
    };
    let cells = (c1 - c0 + 1).saturating_mul(r1 - r0 + 1);
    if cells > MAX_BUCKETS_PER_FEATURE as i64 {
        1
    } else {
        cells.max(1) as usize
    }
}

impl Index {
    fn build(features: &[Feature]) -> Index {
        let mut entries: Vec<(u32, u32)> = Vec::new();
        let mut big: Vec<u32> = Vec::new();
        let n = 1i64 << INDEX_ZOOM;
        for (i, f) in features.iter().enumerate() {
            let Some((c0, c1, r0, r1)) = cell_range(f) else {
                continue;
            };
            let cells = (c1 - c0 + 1).saturating_mul(r1 - r0 + 1);
            let i = i as u32;
            if cells > MAX_BUCKETS_PER_FEATURE as i64 {
                big.push(i);
                continue;
            }
            for c in c0..=c1 {
                for r in r0..=r1 {
                    entries.push(((r * n + c.rem_euclid(n)) as u32, i));
                }
            }
        }
        entries.sort_unstable();
        entries.dedup();
        entries.shrink_to_fit();
        big.shrink_to_fit();
        Index { entries, big }
    }

    /// What the index really holds, in bytes.
    fn held_bytes(&self) -> usize {
        self.entries.capacity() * size_of::<(u32, u32)>() + self.big.capacity() * size_of::<u32>()
    }

    /// Features that may touch the tile (a few pixels of margin), in layer
    /// order, each once.
    fn query(&self, t: TileId, margin_px: f64) -> Vec<u32> {
        let n = i64::from(1u32 << INDEX_ZOOM);
        // The tile in zoom-8 world pixels.
        let s = 2f64.powi(i32::from(INDEX_ZOOM) - i32::from(t.z));
        let span = |v: u32| {
            (
                (f64::from(v) * 256.0 - margin_px) * s / 256.0,
                ((f64::from(v) + 1.0) * 256.0 + margin_px) * s / 256.0,
            )
        };
        let (xa, xb) = span(t.x);
        let (ya, yb) = span(t.y);
        let (c0, c1) = (xa.floor() as i64, xb.floor() as i64);
        let r0 = (ya.floor() as i64).clamp(0, n - 1);
        let r1 = (yb.floor() as i64).clamp(0, n - 1);
        let all_cols = c1 - c0 + 1 >= n;
        let cells = if all_cols { n } else { c1 - c0 + 1 }.saturating_mul(r1 - r0 + 1);
        let mut out: Vec<u32> = self.big.clone();
        if cells as usize > self.entries.len() {
            for &(b, f) in &self.entries {
                let (c, r) = (i64::from(b) % n, i64::from(b) / n);
                let in_col = all_cols || (c - c0).rem_euclid(n) <= c1 - c0;
                if in_col && (r0..=r1).contains(&r) {
                    out.push(f);
                }
            }
        } else {
            let cols: Vec<i64> = if all_cols {
                (0..n).collect()
            } else {
                (c0..=c1).map(|c| c.rem_euclid(n)).collect()
            };
            for c in cols {
                for r in r0..=r1 {
                    let b = (r * n + c) as u32;
                    let start = self.entries.partition_point(|e| e.0 < b);
                    out.extend(
                        self.entries[start..]
                            .iter()
                            .take_while(|e| e.0 == b)
                            .map(|e| e.1),
                    );
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

// --------------------------------------------------------------- tiling

/// Why a tile was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Over {
    /// It took longer than the budget.
    Time,
    /// Its draw list would be over `TILE_OUTPUT_MAX`.
    Size,
}

/// Test hooks and counters shared with the tile workers.
#[derive(Clone, Default)]
struct Hooks {
    /// Microseconds each feature takes more (tests).
    delay_us: Arc<AtomicU64>,
    /// Polygons drawn as an outline for want of time to fill them.
    fills_skipped: Arc<AtomicU64>,
    /// S-52 symbols with a name the library does not know (drawn as dots).
    symbol_fallbacks: Arc<AtomicU64>,
    /// Layer versions alive (made and not yet dropped), and `Prepared`s made.
    alive: Arc<AtomicUsize>,
    prepared: Arc<AtomicUsize>,
}

/// The most a tile's draw list may be, in bytes (an estimate of its
/// encoded size).
const TILE_OUTPUT_MAX: usize = 2 << 20;

fn item_bytes(i: &DrawItem) -> usize {
    match i {
        DrawItem::Triangles { vertices, .. } => 16 + vertices.len() * 8,
        DrawItem::Line { points, .. } => 16 + points.len() * 8,
        DrawItem::Symbol { .. } | DrawItem::PatternMark { .. } => 16,
        DrawItem::Text { text, .. } => 40 + text.len(),
        DrawItem::ClipOut { rings } => rings.iter().map(|r| 8 + r.len() * 8).sum(),
        DrawItem::ClipReset => 1,
        DrawItem::Clear { points, .. } => 16 + points.len() * 8,
    }
}

fn colour_id(r: ColourRole) -> u16 {
    match r {
        ColourRole::Primary => 0,
        ColourRole::Secondary => 1,
        ColourRole::Muted => 2,
        ColourRole::Good => 3,
        ColourRole::Caution => 4,
        ColourRole::Danger => 5,
        ColourRole::Ramp0 => 6,
        ColourRole::Ramp1 => 7,
        ColourRole::Ramp2 => 8,
        ColourRole::Ramp3 => 9,
        ColourRole::Ramp4 => 10,
        ColourRole::Ramp5 => 11,
        ColourRole::Ramp6 => 12,
        ColourRole::Ramp7 => 13,
        ColourRole::Ramp8 => 14,
        ColourRole::Ramp9 => 15,
    }
}

fn dash_of(s: LineStyle) -> LineKind {
    match s {
        LineStyle::Solid => LineKind::Solid,
        LineStyle::Dash => LineKind::Dash,
        LineStyle::Dot => LineKind::Dot,
    }
}

struct Ctx {
    tx0: f64,
    ty0: f64,
    world: f64,
    ppm: f64,
    night: bool,
    opacity: f32,
    /// How far past the tile a symbol's place may be and still show, px.
    reach_px: f64,
}

impl Ctx {
    /// A world pixel, with the copy offset, in tile units.
    fn unit(&self, p: [f64; 2], o: f64) -> [f64; 2] {
        [
            (p[0] + o - self.tx0) * UNITS_PER_PX,
            (p[1] - self.ty0) * UNITS_PER_PX,
        ]
    }

    /// The copies of a span of world x that meet the tile (plus a margin).
    fn copies(&self, w: &[[f64; 2]]) -> Vec<f64> {
        let (mut a, mut b) = (f64::MAX, f64::MIN);
        for p in w {
            a = a.min(p[0]);
            b = b.max(p[0]);
        }
        let m = self.reach_px;
        wrap_offsets(a, b, self.world, self.tx0 - m, self.tx0 + 256.0 + m)
    }

    fn fill_alpha(&self, asked: u8) -> u8 {
        let cap = if self.night {
            FILL_ALPHA_CAP_NIGHT
        } else {
            FILL_ALPHA_CAP
        };
        (f32::from(asked.min(cap)) * self.opacity).round() as u8
    }

    fn width_px(&self, mm: f32) -> f32 {
        (f64::from(mm.clamp(0.05, 10.0)) * self.ppm) as f32
    }
}

fn in_tile(u: [f64; 2]) -> bool {
    (0.0..4096.0).contains(&u[0]) && (0.0..4096.0).contains(&u[1])
}

#[allow(clippy::too_many_arguments)]
fn build_tile(
    st: &Stored,
    t: TileId,
    ppm: f64,
    night: bool,
    opacity: f32,
    at_ms: i64,
    budget: Duration,
    hooks: &Hooks,
) -> Result<Vec<u8>, Over> {
    // The index is normally ready (made at commit). If not, it is made here
    // and the tile's time starts after it.
    let prepared = st.prepared();
    let index = &prepared.index;
    let deadline = Instant::now() + budget;
    let ctx = Ctx {
        tx0: f64::from(t.x) * 256.0,
        ty0: f64::from(t.y) * 256.0,
        world: 256.0 * (1u64 << t.z) as f64,
        ppm,
        night,
        opacity,
        reach_px: (SYMBOL_MM * ppm * SYMBOL_REACH).max(6.0),
    };
    let mut items: Vec<DrawItem> = Vec::new();
    let mut labels: Vec<DrawItem> = Vec::new();
    let mut bytes = 0usize;
    for &i in &index.query(t, ctx.reach_px) {
        // Every feature: the fill of one can be slow, so the time is looked
        // at before each and after the last.
        if Instant::now() >= deadline {
            return Err(Over::Time);
        }
        let delay = hooks.delay_us.load(Ordering::Relaxed);
        if delay > 0 {
            std::thread::sleep(Duration::from_micros(delay));
        }
        let Some(f) = st.features.get(i as usize) else {
            continue;
        };
        if !st.shows(i as usize, at_ms) {
            continue;
        }
        let (ni, nl) = (items.len(), labels.len());
        let overran = lock(&st.slow).iter().any(|&(k, n)| k == i && n >= 2);
        let fill = if overran || prepared.no_fill.binary_search(&i).is_ok() {
            Fill::No
        } else if prepared.unknown.binary_search(&i).is_ok() {
            Fill::Check
        } else {
            Fill::Yes
        };
        let began = Instant::now();
        let (filled, left_out) = draw_feature(
            f,
            t.z,
            &ctx,
            &mut items,
            &mut labels,
            &hooks.fills_skipped,
            fill,
            overran,
        );
        if let Some(why) = left_out {
            st.note_skipped(i, why);
        }
        // A fill that took more than a quarter of the time is not tried
        // again: that polygon is an outline from now on.
        if filled && began.elapsed() > budget / 4 {
            let mut slow = lock(&st.slow);
            if let Some(e) = slow.iter_mut().find(|e| e.0 == i) {
                e.1 = e.1.saturating_add(1);
            } else if slow.len() < 4096 {
                slow.push((i, 1));
            }
        }
        bytes += items[ni..].iter().map(item_bytes).sum::<usize>()
            + labels[nl..].iter().map(item_bytes).sum::<usize>();
        if bytes > TILE_OUTPUT_MAX {
            return Err(Over::Size);
        }
    }
    if Instant::now() >= deadline {
        return Err(Over::Time);
    }
    items.append(&mut labels);
    if items.is_empty() {
        return Ok(Vec::new());
    }
    Ok(DrawList { items }.encode())
}

#[allow(clippy::too_many_arguments)]
fn draw_feature(
    f: &Feature,
    z: u8,
    c: &Ctx,
    items: &mut Vec<DrawItem>,
    labels: &mut Vec<DrawItem>,
    skipped: &AtomicU64,
    fill: Fill,
    slow: bool,
) -> (bool, Option<Why>) {
    let (mut filled, mut left_out) = (false, None);
    let colour = colour_id(f.role);
    match &f.geometry {
        Geometry::Polyline {
            points,
            width_mm,
            style,
            label,
        } => {
            let w = project(points, z);
            for o in c.copies(&w) {
                let pts: Vec<[f64; 2]> = w.iter().map(|p| c.unit(*p, o)).collect();
                for part in tile_clip_line(&pts) {
                    items.push(DrawItem::Line {
                        colour,
                        width_px: c.width_px(*width_mm),
                        dash: dash_of(*style),
                        points: part,
                    });
                }
                if let (Some(l), Some(m)) = (label, pts.get(pts.len() / 2))
                    && in_tile(*m)
                {
                    labels.push(label_item(l, *m, colour, 3.0 * c.ppm + 2.0, 3));
                }
            }
        }
        Geometry::Polygon {
            points,
            width_mm,
            style,
            fill_alpha,
        } => {
            let w = project(points, z);
            let alpha = c.fill_alpha(*fill_alpha);
            for o in c.copies(&w) {
                let ring: Vec<[f64; 2]> = w.iter().map(|p| c.unit(*p, o)).collect();
                if alpha > 0 {
                    filled = fill != Fill::No;
                    let mut why = Why::Crossings;
                    let tri = match fill {
                        Fill::No => None,
                        _ => match tile_clip_ring(&ring) {
                            None => {
                                why = Why::TooManyPoints;
                                None
                            }
                            Some(r) => {
                                // A ring of over 1,000 vertices must not
                                // cross itself at all; one that could not be
                                // counted whole is counted here, on what is
                                // drawn.
                                let max = if r.len() > MAX_FILL_VERTICES {
                                    Some(0)
                                } else if fill == Fill::Check {
                                    Some(MAX_CROSSINGS)
                                } else {
                                    None
                                };
                                match max {
                                    Some(m)
                                        if crossing_state_max(&r, m, TILE_TESTS_PER_VERTEX)
                                            != Crossing::Clear =>
                                    {
                                        None
                                    }
                                    _ => Some(fill_ring(&r)),
                                }
                            }
                        },
                    };
                    match tri {
                        Some(tri) if !tri.is_empty() => items.push(DrawItem::Triangles {
                            colour,
                            alpha,
                            vertices: tri,
                        }),
                        Some(_) => {}
                        // Too complex to fill in time: the outline stays.
                        None => {
                            skipped.fetch_add(1, Ordering::Relaxed);
                            left_out = Some(if fill == Fill::No && slow {
                                Why::Slow
                            } else {
                                why
                            });
                        }
                    }
                }
                if *width_mm > 0.0 {
                    let mut closed = ring.clone();
                    closed.push(ring[0]);
                    for part in tile_clip_line(&closed) {
                        items.push(DrawItem::Line {
                            colour,
                            width_px: c.width_px(*width_mm),
                            dash: dash_of(*style),
                            points: part,
                        });
                    }
                }
            }
        }
        Geometry::Point {
            at,
            symbol,
            rotation_deg,
            label,
        } => {
            let w = project(std::slice::from_ref(at), z);
            for o in c.copies(&w) {
                let u = c.unit(w[0], o);
                // A plugin symbol is lines and filled shapes, which each
                // tile cuts at its edge: drawn in every tile it meets. An
                // S-52 symbol and a label are never cut, so one tile draws
                // them.
                let meets = match symbol {
                    Symbol::Plugin(p) => symbol_meets_tile(*p, u, *rotation_deg, c),
                    Symbol::S52(_) => in_tile(u),
                };
                if !meets {
                    continue;
                }
                symbol_items(symbol, u, *rotation_deg, colour, c, items);
                if let Some(l) = label
                    && in_tile(u)
                {
                    labels.push(label_item(l, u, colour, SYMBOL_MM / 2.0 * c.ppm + 2.0, 3));
                }
            }
        }
        Geometry::Text { at, text } => {
            let w = project(std::slice::from_ref(at), z);
            for o in c.copies(&w) {
                let u = c.unit(w[0], o);
                if in_tile(u) {
                    labels.push(label_item(text, u, colour, 0.0, 2));
                }
            }
        }
    }
    (filled, left_out)
}

fn label_item(text: &str, at: [f64; 2], colour: u16, offset_px: f64, vjust: u8) -> DrawItem {
    DrawItem::Text {
        text: text.to_string(),
        at: [at[0] as f32, at[1] as f32],
        offset_px: [0.0, offset_px as f32],
        size_px: 12.0,
        colour,
        hjust: 1,
        vjust,
        important: false,
    }
}

// -------------------------------------------------------------- symbols

/// The points that bound a plugin symbol (units of [`SYMBOL_MM`], y down),
/// its lines' width and outline aside.
fn symbol_bounds(p: PluginSymbol) -> &'static [[f64; 2]] {
    match p {
        PluginSymbol::Dot => &[[-0.22, -0.22], [0.22, -0.22], [-0.22, 0.22], [0.22, 0.22]],
        PluginSymbol::Cross => &[[-0.4, 0.0], [0.4, 0.0], [0.0, -0.4], [0.0, 0.4]],
        PluginSymbol::Arrow => &[[0.0, 0.5], [0.0, -0.5], [-0.2, -0.12], [0.2, -0.12]],
        PluginSymbol::Barb => &[[0.0, 0.5], [0.0, -0.5], [0.3, -0.35], [0.3, -0.15]],
        PluginSymbol::Flag => &[
            [-FLAG_DOT, -FLAG_DOT],
            [FLAG_DOT, -FLAG_DOT],
            [-FLAG_DOT, FLAG_DOT],
            [FLAG_DOT, FLAG_DOT],
            FLAG_TOP,
            FLAG_TIP,
        ],
        PluginSymbol::Boat => &[
            [0.0, -0.5],
            [0.2, -0.1],
            [0.2, 0.4],
            [-0.2, 0.4],
            [-0.2, -0.1],
        ],
    }
}

/// Whether the box around a symbol at `u` (tile units), turned `rot_deg`
/// clockwise, overlaps the tile.
fn symbol_meets_tile(sym: PluginSymbol, u: [f64; 2], rot_deg: f32, c: &Ctx) -> bool {
    let size = SYMBOL_MM * c.ppm * UNITS_PER_PX;
    // Half a line, and the outline some symbols have under it.
    let pad = (0.2 * c.ppm + f64::from(glyphs::OUTLINE_PX)) * UNITS_PER_PX;
    let (s, co) = f64::from(rot_deg).to_radians().sin_cos();
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for &[x, y] in symbol_bounds(sym) {
        let p = [x * co - y * s, x * s + y * co];
        for k in 0..2 {
            lo[k] = lo[k].min(u[k] + p[k] * size);
            hi[k] = hi[k].max(u[k] + p[k] * size);
        }
    }
    (0..2).all(|k| hi[k] + pad > 0.0 && lo[k] - pad < 4096.0)
}

/// A symbol as draw-list items at `at` (tile units), turned `rot_deg`
/// clockwise. The plugin set is drawn at 6 mm from lines and triangles.
fn symbol_items(
    sym: &Symbol,
    at: [f64; 2],
    rot_deg: f32,
    colour: u16,
    c: &Ctx,
    out: &mut Vec<DrawItem>,
) {
    let plugin = match sym {
        Symbol::S52(name) => {
            // Known by name (checked when the layer was taken in); a miss
            // here cannot happen, and draws nothing.
            if let Some(def) = Library::builtin().symbol(name) {
                out.push(DrawItem::Symbol {
                    id: def.id,
                    at: [at[0] as f32, at[1] as f32],
                    rotation_deg: rot_deg,
                    size: 1.0,
                });
            }
            return;
        }
        Symbol::Plugin(p) => *p,
    };
    let size = SYMBOL_MM * c.ppm * UNITS_PER_PX;
    let (s, co) = f64::from(rot_deg).to_radians().sin_cos();
    // A point of the unit shape (x right, y down, 1 = 6 mm), turned and placed.
    let at_ = |p: [f64; 2]| -> [f32; 2] {
        let (x, y) = (p[0] * size, p[1] * size);
        [
            (at[0] + x * co - y * s) as f32,
            (at[1] + x * s + y * co) as f32,
        ]
    };
    let stroke = (0.4 * c.ppm) as f32;
    let line = |pts: &[[f64; 2]]| DrawItem::Line {
        colour,
        width_px: stroke,
        dash: LineKind::Solid,
        points: pts.iter().map(|p| at_(*p)).collect(),
    };
    let fill = |pts: &[[f64; 2]]| DrawItem::Triangles {
        colour,
        alpha: 255,
        vertices: pts.iter().map(|p| at_(*p)).collect(),
    };
    // A filled circle about the place.
    let disc = |radius: f64, colour: u16| {
        let n = 12;
        let ring = |k: usize| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            [radius * a.cos(), radius * a.sin()]
        };
        let mut v = Vec::with_capacity(n * 3);
        for k in 0..n {
            v.extend([[0.0, 0.0], ring(k), ring(k + 1)].map(&at_));
        }
        DrawItem::Triangles {
            colour,
            alpha: 255,
            vertices: v,
        }
    };
    // The dot, the flag and the boat mark a place: an outline under them, as
    // under the wind barbs, so that they stand out on any chart.
    let edge = f64::from(glyphs::OUTLINE_PX) / (SYMBOL_MM * c.ppm);
    let under = |pts: &[[f64; 2]]| DrawItem::Line {
        colour: glyphs::OUTLINE,
        width_px: stroke + 2.0 * glyphs::OUTLINE_PX,
        dash: LineKind::Solid,
        points: pts.iter().map(|p| at_(*p)).collect(),
    };
    match plugin {
        PluginSymbol::Dot => {
            out.push(disc(0.22 + edge, glyphs::OUTLINE));
            out.push(disc(0.22, colour));
        }
        PluginSymbol::Cross => {
            out.push(line(&[[-0.4, 0.0], [0.4, 0.0]]));
            out.push(line(&[[0.0, -0.4], [0.0, 0.4]]));
        }
        PluginSymbol::Arrow => {
            out.push(line(&[[0.0, 0.5], [0.0, -0.2]]));
            out.push(fill(&[[0.0, -0.5], [-0.2, -0.12], [0.2, -0.12]]));
        }
        PluginSymbol::Barb => {
            out.push(line(&[[0.0, 0.5], [0.0, -0.5]]));
            out.push(line(&[[0.0, -0.5], [0.3, -0.35]]));
            out.push(line(&[[0.0, -0.3], [0.3, -0.15]]));
        }
        PluginSymbol::Flag => {
            let pennant = [FLAG_TOP, FLAG_TIP, [0.0, -0.6]];
            out.push(under(&[
                [0.0, 0.0],
                pennant[2],
                FLAG_TIP,
                FLAG_TOP,
                pennant[2],
            ]));
            out.push(disc(FLAG_DOT + edge, glyphs::OUTLINE));
            out.push(line(&[[0.0, 0.0], FLAG_TOP]));
            out.push(fill(&pennant));
            out.push(disc(FLAG_DOT, colour));
        }
        // A light hull with an edge in its colour: it lies on a route
        // drawn in that same colour.
        PluginSymbol::Boat => {
            let [bow, right, aft_right, aft_left, left] = [
                [0.0, -0.5],
                [0.2, -0.1],
                [0.2, 0.4],
                [-0.2, 0.4],
                [-0.2, -0.1],
            ];
            let around = [bow, right, aft_right, aft_left, left, bow];
            out.push(under(&around));
            let hull = [
                [bow, right, aft_right],
                [bow, aft_right, aft_left],
                [bow, aft_left, left],
            ];
            out.push(DrawItem::Triangles {
                colour: glyphs::OUTLINE,
                alpha: 255,
                vertices: hull.as_flattened().iter().map(|p| at_(*p)).collect(),
            });
            out.push(line(&around));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_fill_is_said_to_be_slow() {
        assert!(why_text(Why::Slow).contains("too slow"));
        assert!(!why_text(Why::Slow).contains("cross"));
        assert!(why_text(Why::Crossings).contains("cross"));
    }
}
