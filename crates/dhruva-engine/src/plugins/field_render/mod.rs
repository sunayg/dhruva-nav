// SPDX-License-Identifier: GPL-3.0-or-later

//! Field layers and field tiles (design §5.2).
//!
//! A **field layer** is one (publisher, model, quantity, level): the model
//! is the field's `source` text. Its id is made from that identity, not the
//! dataset, so it outlives a `replace` and a new download. Each dataset is
//! a *run* of the layer (antimeridian parts 0 and 1 joined). At each place
//! one run is shown (`Layer::shown`): the newest readable run that has a
//! data at that time and has the place in its area, so an older run
//! fills in where the newest has none, or when the newest cannot be read,
//! and two areas of one model are both on the chart. The row gives the
//! age of the oldest of them; only the newest (`Layer::pick`) is pinned, the others
//! are left to the store's own room rules and are never deleted at once.
//! An upload still arriving is no run.
//! A layer is on the chart when its plugin asked for one of its fields
//! (`fields.show`) and the person has not switched that plugin off; its
//! runs are then those fields alone, drawn with the look asked for.
//!
//! A **look** is `barbs`, `arrows`, `isolines` (`isolines_fine` is the same
//! with lines every 2 hPa), `shading` or `numbers`. `shading` is an RGBA
//! PNG; every other look is a draw list whose colour ids index the plugin
//! palette ([`dhruva_s52::plugin_palette`]).
//!
//! Barbs and arrows sit on a lattice that is fixed on the world pixels, the
//! theme's spacing apart at a whole zoom. Each is a symbol ([`glyphs`]) and,
//! like text, is not cut by the painter: it belongs to the one tile that
//! holds its lattice point.
//!
//! A wind or current has two tiles: the wash (a PNG, [`wash`]) and the marks
//! over it (a draw list: barbs and the gale line, or arrows).
//!
//! A **field tile** is made at the time it is asked for (the chart time the
//! app showed when it asked: during Play the chart time may have moved on
//! before the tile is made), by sampling the field store (so a time between
//! two steps is interpolated), on the plugin tile
//! workers and within their 500 ms budget: never on the supervisor, never
//! under `core`. A tile that is over budget is `None` and is not cached.
//! Tiles are kept in a cache of their own ([`FIELD_CACHE_BYTES`]), never the
//! chart's and never the plugin layers'.
//!
//! The chart time that is "now" follows the clock; so that every call does
//! not make a new cache key, tiles at "now" are asked for the minute (the
//! app floors the time it asks with; the headless renderer and the rows
//! use `Engine::field_time_ms`, which does the same).

pub mod arrows;
pub mod barbs;
pub mod gale;
pub mod glyphs;
pub mod isolines;
pub mod ramps;
pub mod shading;
pub mod values_at;
pub mod wash;

pub use values_at::{FieldGap, FieldHere, FieldNumber, PointValue};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dhruva_core::{
    ColourMode, LatLon, TileId, lonlat_to_world_px, tile_bounds, world_px_to_lonlat,
};
use dhruva_plugin_protocol::{Bbox, FieldInfo, FieldLevel, FieldQuantity, LookName};
use dhruva_s52::LOGICAL_PX_PER_MM;
use dhruva_s52::drawlist::{DrawItem, DrawList};

use super::fields::FieldStore;
use super::{PluginState, lock};
use crate::engine::{Engine, checked_tile};
use crate::error::EngineError;
use glyphs::MarkSizes;

type Result<T> = std::result::Result<T, EngineError>;

/// The most the field tile cache holds, in bytes.
#[cfg(not(target_os = "android"))]
pub const FIELD_CACHE_BYTES: usize = 8 << 20;
#[cfg(target_os = "android")]
pub const FIELD_CACHE_BYTES: usize = 4 << 20;

/// Cost of an entry besides its bytes, so that empty tiles count too.
const ENTRY_OVERHEAD: usize = 128;

/// How far apart the labels of the `numbers` look are, in millimetres.
pub const NUMBERS_SPACING_MM: f32 = 20.0;

/// Size of label text, in millimetres.
const NUMBERS_TEXT_MM: f32 = 3.2;

/// Rows of the shading's blocks sampled at once.
const SAMPLE_CHUNK_ROWS: usize = 78;

/// The most draw items one field tile may hold. A real dense tile (a deep
/// low at 2 hPa, at the densest screen) has a few hundred.
pub const MAX_FIELD_TILE_ITEMS: usize = 10_000;
/// The most vertices (of lines and triangles) one field tile may hold.
pub const MAX_FIELD_TILE_VERTICES: usize = 100_000;

/// What a drawn look writes its items into. Every look goes through it,
/// so the cap on one tile's work, and the tile's deadline, hold for each
/// look and for any look added later: `push` says no once the tile has its
/// share of items or vertices, or its time is up, and the look stops.
/// A capped tile keeps what was drawn before the cap.
pub struct Sink {
    items: Vec<DrawItem>,
    vertices: usize,
    /// Units of work that make no items (contour segments).
    work: usize,
    max_items: usize,
    max_vertices: usize,
    deadline: Instant,
    capped: bool,
    timed_out: bool,
}

impl Sink {
    pub fn new(max_items: usize, max_vertices: usize, deadline: Instant) -> Sink {
        Sink {
            items: Vec::new(),
            vertices: 0,
            work: 0,
            max_items,
            max_vertices,
            deadline,
            capped: false,
            timed_out: false,
        }
    }

    /// A sink with the caps of a tile.
    fn for_tile(deadline: Instant) -> Sink {
        Sink::new(MAX_FIELD_TILE_ITEMS, MAX_FIELD_TILE_VERTICES, deadline)
    }

    /// Add an item. `false`: it was not added and the look must stop.
    pub fn push(&mut self, item: DrawItem) -> bool {
        if self.capped || self.timed_out {
            return false;
        }
        let n = match &item {
            DrawItem::Triangles { vertices, .. } => vertices.len(),
            DrawItem::Line { points, .. } => points.len(),
            _ => 0,
        };
        if self.items.len() + 1 > self.max_items || self.vertices + n > self.max_vertices {
            self.capped = true;
            return false;
        }
        // The clock is read every so often, not for each item.
        if self.items.len().is_multiple_of(64) && Instant::now() >= self.deadline {
            self.timed_out = true;
            return false;
        }
        self.vertices += n;
        self.items.push(item);
        true
    }

    /// Add items until one is refused.
    pub fn extend(&mut self, items: impl IntoIterator<Item = DrawItem>) -> bool {
        items.into_iter().all(|i| self.push(i))
    }

    /// Is the time up? (For the loops that make no items.)
    pub fn tick(&mut self) -> bool {
        if Instant::now() >= self.deadline {
            self.timed_out = true;
        }
        !self.timed_out
    }

    /// Count `n` units of work that make no items (contour segments)
    /// against a budget of the tile as large as its vertices'.
    pub fn work(&mut self, n: usize) -> bool {
        if self.work + n > self.max_vertices {
            self.capped = true;
            return false;
        }
        self.work += n;
        true
    }

    pub fn items(&self) -> usize {
        self.items.len()
    }
    pub fn vertices(&self) -> usize {
        self.vertices
    }
    pub fn capped(&self) -> bool {
        self.capped
    }
    pub fn timed_out(&self) -> bool {
        self.timed_out
    }

    /// The tile's bytes (empty for nothing drawn) and whether the cap was
    /// reached; `Over::Time` if the time was up.
    fn finish(self) -> std::result::Result<(Vec<u8>, bool), Over> {
        if self.timed_out {
            return Err(Over::Time);
        }
        if self.items.is_empty() {
            return Ok((Vec::new(), self.capped));
        }
        Ok((DrawList { items: self.items }.encode(), self.capped))
    }
}

/// The colour of the numbers: the marks' ink.
const TEXT_COLOUR: u16 = glyphs::INK;

/// Most points of one `sample` call (the field store's limit is 10 000).
const SAMPLE_POINTS: usize = 8000;

/// How a field layer is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldLook {
    Barbs,
    Arrows,
    Isolines,
    IsolinesFine,
    Shading,
    Numbers,
}

impl From<LookName> for FieldLook {
    fn from(l: LookName) -> Self {
        match l {
            LookName::Barbs => FieldLook::Barbs,
            LookName::Arrows => FieldLook::Arrows,
            LookName::Isolines => FieldLook::Isolines,
            LookName::IsolinesFine => FieldLook::IsolinesFine,
            LookName::Shading => FieldLook::Shading,
            LookName::Numbers => FieldLook::Numbers,
        }
    }
}

impl FieldLook {
    pub fn as_str(self) -> &'static str {
        match self {
            FieldLook::Barbs => "barbs",
            FieldLook::Arrows => "arrows",
            FieldLook::Isolines => "isolines",
            FieldLook::IsolinesFine => "isolines_fine",
            FieldLook::Shading => "shading",
            FieldLook::Numbers => "numbers",
        }
    }

    pub fn parse(s: &str) -> Option<FieldLook> {
        Some(match s {
            "barbs" => FieldLook::Barbs,
            "arrows" => FieldLook::Arrows,
            "isolines" => FieldLook::Isolines,
            "isolines_fine" => FieldLook::IsolinesFine,
            "shading" => FieldLook::Shading,
            "numbers" => FieldLook::Numbers,
            _ => return None,
        })
    }
}

/// The quantities that have a field layer: the sailing set (§5.2).
pub fn is_layer_quantity(q: FieldQuantity) -> bool {
    use FieldQuantity as Q;
    matches!(
        q,
        Q::WindMps
            | Q::GustMps
            | Q::PressureMslPa
            | Q::CurrentMps
            | Q::WaveHeightM
            | Q::WaveDirMeanFromDeg
            | Q::WaveDirPeakFromDeg
            | Q::WavePeriodMeanS
            | Q::WavePeriodPeakS
            | Q::RainRateKgM2S
    )
}

/// The looks a quantity can have (§5.2), the default first. `numbers`
/// is there for every quantity: it is also what a look that is not built
/// yet falls back to, so a person can always read values.
pub fn looks_of(q: FieldQuantity) -> Vec<FieldLook> {
    let mut looks = table_looks(q);
    if !looks.contains(&FieldLook::Numbers) {
        looks.push(FieldLook::Numbers);
    }
    looks
}

fn table_looks(q: FieldQuantity) -> Vec<FieldLook> {
    use FieldLook as L;
    use FieldQuantity as Q;
    match q {
        Q::WindMps => vec![L::Barbs, L::Shading, L::Arrows, L::Numbers],
        Q::GustMps => vec![L::Shading, L::Numbers],
        Q::PressureMslPa => vec![L::Isolines, L::IsolinesFine, L::Shading],
        Q::WaveHeightM => vec![L::Shading, L::Isolines, L::Numbers],
        Q::WaveDirMeanFromDeg | Q::WaveDirPeakFromDeg => vec![L::Arrows, L::Numbers],
        Q::WavePeriodMeanS | Q::WavePeriodPeakS => vec![L::Numbers],
        Q::RainRateKgM2S => vec![L::Shading],
        Q::CurrentMps => vec![L::Arrows, L::Shading, L::Numbers],
        _ => vec![L::Numbers],
    }
}

/// What the app shows for a field layer.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldLayerInfo {
    pub id: String,
    pub publisher: String,
    /// The plugin that has it on the chart, which need not be the one that
    /// published it. `None`: it is not on the chart.
    pub shown_by: Option<String>,
    pub dataset: String,
    pub quantity: FieldQuantity,
    pub level: FieldLevel,
    /// The source text the plugin gave ("GFS 0.25° · NOAA").
    pub source: String,
    /// The run on the chart at the chart time; of several areas, the oldest.
    pub run_ms: i64,
    /// The steps of the field, UTC milliseconds.
    pub valid_times: Vec<i64>,
    pub on: bool,
    pub look: FieldLook,
    /// The looks the quantity has.
    pub looks: Vec<FieldLook>,
    /// The look has a wash or shading: [`Engine::field_wash_tile`].
    pub wash: bool,
    /// The look has marks over it: [`Engine::field_marks_tile`].
    pub marks: bool,
    /// Does the chart time fall within the steps? (Outside, nothing is
    /// drawn.)
    pub in_range_at_chart_time: bool,
    /// The publishing plugin was stopped by a fault: the field is kept, not
    /// updated.
    pub stopped: bool,
    /// Changes whenever the layer's data does (a replace, even with the
    /// same run, or the other antimeridian part arriving): tiles drawn
    /// before are of old data.
    pub generation: u64,
}

/// A field tile: a `DDL3` draw list (plugin palette) or an RGBA PNG.
#[derive(Debug, Clone)]
pub enum FieldTile {
    DrawList(Arc<Vec<u8>>),
    Png(Arc<Vec<u8>>),
}

/// The two tiles a field can be drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Part {
    /// Colour under the marks, a PNG.
    Wash,
    /// Barbs, arrows, lines and numbers, a draw list.
    Marks,
}

/// Is there colour under the marks of this look? A current's arrows have it:
/// it is what shows their speed.
pub fn has_wash(q: FieldQuantity, look: FieldLook) -> bool {
    look == FieldLook::Shading || (q == FieldQuantity::CurrentMps && look == FieldLook::Arrows)
}

/// Has this look marks? Shaded wind has its barbs and gale line, shaded
/// current its arrows.
pub fn has_marks(q: FieldQuantity, look: FieldLook) -> bool {
    look != FieldLook::Shading || matches!(q, FieldQuantity::WindMps | FieldQuantity::CurrentMps)
}

// ------------------------------------------------------------------ cache

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    layer: String,
    /// The layer's generation: a replaced field makes new keys.
    generation: u64,
    look: FieldLook,
    part: Part,
    sizes: [u32; 7],
    time_ms: i64,
    tile: (u8, u32, u32),
    ppm_bits: u32,
    mode: u8,
}

/// Tiles by key, least recently used out first, bounded in bytes.
struct Cache {
    map: HashMap<Key, (Arc<Vec<u8>>, u64)>,
    order: BTreeMap<u64, Key>,
    tick: u64,
    held: usize,
    max: usize,
}

fn cost(k: &Key, b: &[u8]) -> usize {
    b.len() + ENTRY_OVERHEAD + k.layer.len()
}

impl Cache {
    fn new(max: usize) -> Cache {
        Cache {
            map: HashMap::new(),
            order: BTreeMap::new(),
            tick: 0,
            held: 0,
            max,
        }
    }

    fn get(&mut self, k: &Key) -> Option<Arc<Vec<u8>>> {
        let (bytes, old) = {
            let (b, t) = self.map.get(k)?;
            (b.clone(), *t)
        };
        self.tick += 1;
        self.order.remove(&old);
        self.order.insert(self.tick, k.clone());
        if let Some(e) = self.map.get_mut(k) {
            e.1 = self.tick;
        }
        Some(bytes)
    }

    fn remove(&mut self, k: &Key) {
        if let Some((b, t)) = self.map.remove(k) {
            self.order.remove(&t);
            self.held -= cost(k, &b);
        }
    }

    fn insert(&mut self, k: Key, bytes: Arc<Vec<u8>>) {
        self.remove(&k);
        let need = cost(&k, &bytes);
        if need > self.max {
            return;
        }
        while self.held + need > self.max {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some((b, _)) = self.map.remove(&oldest) {
                self.held -= cost(&oldest, &b);
            }
        }
        self.tick += 1;
        self.held += need;
        self.order.insert(self.tick, k.clone());
        self.map.insert(k, (bytes, self.tick));
    }

    fn clear_layer(&mut self, layer: &str) {
        let keys: Vec<Key> = self
            .map
            .keys()
            .filter(|k| k.layer == layer)
            .cloned()
            .collect();
        for k in keys {
            self.remove(&k);
        }
    }

    fn set_max(&mut self, max: usize) {
        self.max = max;
        while self.held > self.max {
            let Some((_, oldest)) = self.order.pop_first() else {
                break;
            };
            if let Some((b, _)) = self.map.remove(&oldest) {
                self.held -= cost(&oldest, &b);
            }
        }
    }
}

struct State {
    cache: Cache,
    /// The generation each layer had when the cache last looked.
    seen: HashMap<String, u64>,
    /// Layers whose cap has been said (once each, until the layer changes).
    capped_said: std::collections::HashSet<String>,
    /// The sizes of the marks, from the app's theme.
    sizes: MarkSizes,
    /// The sprite atlases last made, newest last.
    atlases: Vec<(AtlasKey, Atlas)>,
}

/// The mode, sizes and scale an atlas was made for.
type AtlasKey = (u8, [u32; 7], u32);
/// The sprites: the atlas PNG and where each one is in it.
pub type Atlas = Arc<(Vec<u8>, Vec<glyphs::Sprite>)>;
/// Atlases kept: one for each colour mode, and one more.
const ATLASES: usize = 4;

/// The field tile cache and what it knows about the layers.
pub struct FieldRender {
    state: Mutex<State>,
}

impl Default for FieldRender {
    fn default() -> Self {
        FieldRender::new()
    }
}

impl FieldRender {
    pub fn new() -> FieldRender {
        FieldRender {
            state: Mutex::new(State {
                cache: Cache::new(FIELD_CACHE_BYTES),
                seen: HashMap::new(),
                capped_said: std::collections::HashSet::new(),
                sizes: MarkSizes::COMFORTABLE,
                atlases: Vec::new(),
            }),
        }
    }

    /// Drop the entries of a layer that was replaced or removed.
    fn refresh(&self, layers: &[(String, u64)]) {
        let mut g = lock(&self.state);
        let gone: Vec<String> = g
            .seen
            .keys()
            .filter(|id| !layers.iter().any(|(l, _)| l == *id))
            .cloned()
            .collect();
        for id in gone {
            g.cache.clear_layer(&id);
            g.capped_said.remove(&id);
            g.seen.remove(&id);
        }
        for (id, generation) in layers {
            if g.seen.get(id).is_some_and(|old| old != generation) {
                g.cache.clear_layer(id);
                g.capped_said.remove(id);
            }
            g.seen.insert(id.clone(), *generation);
        }
    }

    /// Is this the first time the layer's cap is said?
    fn first_cap(&self, layer: &str) -> bool {
        lock(&self.state).capped_said.insert(layer.to_string())
    }

    fn get(&self, k: &Key) -> Option<Arc<Vec<u8>>> {
        lock(&self.state).cache.get(k)
    }

    fn put(&self, k: Key, bytes: Arc<Vec<u8>>) {
        lock(&self.state).cache.insert(k, bytes);
    }

    pub fn sizes(&self) -> MarkSizes {
        lock(&self.state).sizes
    }

    pub fn set_sizes(&self, sizes: MarkSizes) {
        lock(&self.state).sizes = sizes.sane();
    }

    /// The sprites of `mode` at the sizes set and `scale`, made once.
    fn atlas(&self, mode: ColourMode, scale: f32) -> Atlas {
        let sizes = self.sizes();
        let key = (mode as u8, sizes.bits(), scale.to_bits());
        if let Some((_, a)) = lock(&self.state).atlases.iter().find(|(k, _)| *k == key) {
            return a.clone();
        }
        // Drawn outside the lock: tiles are not held up by it.
        let made = Arc::new(glyphs::atlas(mode, &sizes, scale));
        let mut g = lock(&self.state);
        if g.atlases.len() >= ATLASES {
            g.atlases.remove(0);
        }
        g.atlases.push((key, made.clone()));
        made
    }

    /// (entries, bytes held).
    pub fn stats(&self) -> (usize, usize) {
        let g = lock(&self.state);
        (g.cache.map.len(), g.cache.held)
    }

    pub fn set_cap(&self, bytes: usize) {
        lock(&self.state).cache.set_max(bytes);
    }
}

// ----------------------------------------------------------------- layers

/// One run of a field layer (one dataset), its parts joined.
#[derive(Clone)]
struct Group {
    /// The run's own id (publisher, dataset, quantity, level).
    run_id: String,
    publisher: String,
    dataset: String,
    quantity: FieldQuantity,
    level: FieldLevel,
    source: String,
    run_ms: i64,
    valid_times: Vec<i64>,
    /// Field ids, part 0 first.
    ids: Vec<(u8, String)>,
    areas: Vec<Bbox>,
    generation: u64,
    /// The latest generation of its parts: the order the runs came in.
    newest_gen: u64,
    /// No read of any part's file has failed.
    readable: bool,
    /// The field this layer is drawn with besides its own: the wave period
    /// that gives the length of a wave direction's arrows.
    aux: Option<String>,
}

/// A field layer: every run of one (publisher, model, quantity, level),
/// newest first. One run is shown at each place ([`Layer::shown`]).
struct Layer {
    id: String,
    publisher: String,
    quantity: FieldQuantity,
    level: FieldLevel,
    runs: Vec<Group>,
    /// Changes when any run's data does.
    generation: u64,
}

impl Layer {
    /// The run the row names at `at_ms`: the newest readable run with a
    /// data then; else the newest readable run; else the newest. A run still
    /// arriving is not in the store's list, so it is never picked.
    fn pick(&self, at_ms: i64) -> &Group {
        let mut readable = self.runs.iter().filter(|g| g.readable);
        readable
            .clone()
            .find(|g| g.in_range(at_ms))
            .or_else(|| readable.next())
            .unwrap_or(&self.runs[0])
    }

    /// The runs on the chart at `at_ms`, newest first: the readable ones
    /// with data then, but not one whose whole area a newer one has.
    /// Where two overlap the newer is shown ([`sample_shown`]).
    fn shown(&self, at_ms: i64) -> Vec<&Group> {
        let mut out: Vec<&Group> = Vec::new();
        for g in &self.runs {
            if g.readable && g.in_range(at_ms) && !out.iter().any(|n| n.covers_area_of(g)) {
                out.push(g);
            }
        }
        out
    }

    /// The steps at which some run is shown: the newest's, and an older
    /// run's where no newer one over its area has data.
    fn steps(&self) -> Vec<i64> {
        let mut runs: Vec<&Group> = self.runs.iter().filter(|g| g.readable).collect();
        if runs.is_empty() {
            runs = self.runs.iter().collect();
        }
        let mut covered: Vec<(i64, i64, &Group)> = Vec::new();
        let mut out = Vec::new();
        for g in runs {
            out.extend(g.valid_times.iter().copied().filter(|t| {
                !covered
                    .iter()
                    .any(|(a, b, n)| a <= t && t <= b && n.covers_area_of(g))
            }));
            if let (Some(a), Some(b)) = (g.valid_times.first(), g.valid_times.last()) {
                covered.push((*a, *b, g));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// The period field a wave direction's arrows take their length from.
fn period_partner(q: FieldQuantity) -> Option<FieldQuantity> {
    match q {
        FieldQuantity::WaveDirMeanFromDeg => Some(FieldQuantity::WavePeriodMeanS),
        FieldQuantity::WaveDirPeakFromDeg => Some(FieldQuantity::WavePeriodPeakS),
        _ => None,
    }
}

fn level_text(l: FieldLevel) -> String {
    match l {
        FieldLevel::Surface => "surface".into(),
        FieldLevel::HeightM(h) => format!("{h}m"),
        FieldLevel::LevelHpa(p) => format!("{p}hpa"),
        FieldLevel::Sequence(n) => format!("seq{n}"),
    }
}

/// The id of one run (dataset) of a layer.
fn run_id(publisher: &str, dataset: &str, q: FieldQuantity, level: FieldLevel) -> String {
    format!("{publisher}/{dataset}/{q:?}/{}", level_text(level))
}

/// The id of a field layer: publisher, model (`source`), quantity and
/// level. Not the dataset: it outlives a new download.
fn layer_id(publisher: &str, source: &str, q: FieldQuantity, level: FieldLevel) -> String {
    format!("{publisher}/{source}/{q:?}/{}", level_text(level))
}

/// The field layers of the store, runs newest first. Parts of a run are
/// joined; a wave direction knows the period of its own run. A layer with a
/// field on the chart (`on_chart`) is made of those fields alone; any other
/// is made of all it has.
fn layers_of(fields: &FieldStore, on_chart: &HashMap<String, FieldLook>) -> Vec<Layer> {
    let listed = fields.list_for_layers();
    let layer_of = |info: &FieldInfo| {
        let m = &info.meta;
        layer_id(&info.publisher, &m.source, m.quantity, m.level)
    };
    let shown: HashSet<String> = listed
        .iter()
        .filter(|(info, ..)| on_chart.contains_key(&info.id))
        .map(|(info, ..)| layer_of(info))
        .collect();
    let mut by: BTreeMap<String, Group> = BTreeMap::new();
    for (info, generation, readable) in listed {
        let meta = &info.meta;
        if !is_layer_quantity(meta.quantity)
            || (shown.contains(&layer_of(&info)) && !on_chart.contains_key(&info.id))
        {
            continue;
        }
        let id = run_id(&info.publisher, &meta.dataset, meta.quantity, meta.level);
        let g = by.entry(id.clone()).or_insert_with(|| Group {
            run_id: id,
            publisher: info.publisher.clone(),
            dataset: meta.dataset.clone(),
            quantity: meta.quantity,
            level: meta.level,
            source: meta.source.clone(),
            run_ms: meta.run_time_ms,
            valid_times: meta.valid_times_ms.clone(),
            ids: Vec::new(),
            areas: Vec::new(),
            generation: 0,
            newest_gen: 0,
            readable: true,
            aux: None,
        });
        g.ids.push((meta.part, info.id.clone()));
        g.areas.push(info.area);
        g.generation = g.generation.wrapping_add(generation);
        g.newest_gen = g.newest_gen.max(generation);
        g.readable &= readable;
    }
    for g in by.values_mut() {
        g.ids.sort();
    }
    // Wave direction takes its arrows' length from the period of the
    // same run: its tiles must be made again when that is replaced.
    let aux: Vec<(String, String, u64)> = by
        .values()
        .filter_map(|g| {
            let q = period_partner(g.quantity)?;
            let p = by.get(&run_id(&g.publisher, &g.dataset, q, g.level))?;
            Some((g.run_id.clone(), p.ids.first()?.1.clone(), p.generation))
        })
        .collect();
    for (id, field, generation) in aux {
        if let Some(g) = by.get_mut(&id) {
            g.aux = Some(field);
            g.generation = g.generation.wrapping_add(generation.rotate_left(32));
        }
    }
    let mut layers: BTreeMap<String, Layer> = BTreeMap::new();
    for g in by.into_values() {
        let id = layer_id(&g.publisher, &g.source, g.quantity, g.level);
        let l = layers.entry(id.clone()).or_insert_with(|| Layer {
            id,
            publisher: g.publisher.clone(),
            quantity: g.quantity,
            level: g.level,
            runs: Vec::new(),
            generation: 0,
        });
        l.generation = l
            .generation
            .rotate_left(7)
            .wrapping_add(g.generation)
            .wrapping_add(g.newest_gen);
        l.runs.push(g);
    }
    for l in layers.values_mut() {
        // Newest run first; of two of one run, the one that came last.
        l.runs
            .sort_by_key(|g| std::cmp::Reverse((g.run_ms, g.newest_gen)));
        // A run that became unreadable shows another: new tiles.
        let bad = l.runs.iter().filter(|g| !g.readable).count() as u64;
        l.generation = l.generation.wrapping_add(bad.rotate_left(48));
    }
    layers.into_values().collect()
}

/// A layer, and whether its plugin has it on the chart.
struct Entry {
    layer: Layer,
    on: bool,
    shown_by: Option<String>,
    look: FieldLook,
}

impl Group {
    /// All of `other`'s area is in this run's: each of its parts is in one
    /// of these.
    fn covers_area_of(&self, other: &Group) -> bool {
        // Two runs of one request can differ in the last digits.
        const EPS: f64 = 1e-3;
        other.areas.iter().all(|o| {
            self.areas.iter().any(|a| {
                a.south_deg <= o.south_deg + EPS
                    && a.north_deg >= o.north_deg - EPS
                    && a.west_deg <= o.west_deg + EPS
                    && a.east_deg >= o.east_deg - EPS
            })
        })
    }

    /// The point is in the run's area. A point at 180 is also at -180.
    fn has_point(&self, lat: f64, lon: f64) -> bool {
        has_point(&self.areas, lat, lon)
    }

    fn in_range(&self, at_ms: i64) -> bool {
        match (self.valid_times.first(), self.valid_times.last()) {
            (Some(a), Some(b)) => (*a..=*b).contains(&at_ms),
            _ => false,
        }
    }

    /// Does the field reach the tile? A tile of a drawn look also takes
    /// what its neighbours' glyphs reach into it: half a tile more.
    fn touches(&self, tile: TileId, grown: bool) -> bool {
        let b = tile_bounds(tile);
        let (gx, gy) = if grown {
            ((b.east - b.west) / 2.0, (b.north - b.south) / 2.0)
        } else {
            (0.0, 0.0)
        };
        self.areas.iter().any(|a| {
            a.south_deg < b.north + gy
                && a.north_deg > b.south - gy
                && a.west_deg < b.east + gx
                && a.east_deg > b.west - gx
        })
    }
}

impl Engine {
    /// The time a field is drawn at: the chart time, and for "now" the
    /// clock's minute (so a tile at "now" has one key for a minute).
    pub(crate) fn field_time_ms(&self) -> i64 {
        let c = self.chart_time();
        if c.is_now {
            c.utc_ms.saturating_sub(c.utc_ms.rem_euclid(60_000))
        } else {
            c.utc_ms
        }
    }

    /// Every field layer, and how it is on the chart. As a side effect it
    /// drops the cached tiles of a layer that was replaced or removed: so
    /// every caller that reads the layers keeps those right.
    fn field_entries(&self) -> Vec<Entry> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let on_chart = m.fields().on_chart();
        let entries: Vec<Entry> = layers_of(m.fields(), &on_chart)
            .into_iter()
            .map(|layer| {
                // The newest run on the chart says how the layer is drawn.
                let first = layer
                    .runs
                    .iter()
                    .flat_map(|g| &g.ids)
                    .find_map(|(_, id)| Some((id, *on_chart.get(id)?)));
                let look = first.map(|(_, look)| look);
                Entry {
                    shown_by: first.and_then(|(id, _)| m.fields().shown_by(id)),
                    on: look.is_some(),
                    look: look.unwrap_or_else(|| looks_of(layer.quantity)[0]),
                    layer,
                }
            })
            .collect();
        m.shared.field_render.refresh(
            &entries
                .iter()
                .map(|e| (e.layer.id.clone(), e.layer.generation))
                .collect::<Vec<_>>(),
        );
        entries
    }

    /// The field layers: one for each field the plugins published in the
    /// sailing set, parts joined. Their rows are in the app.
    pub fn field_layers(&self) -> Vec<FieldLayerInfo> {
        let at = self.field_time_ms();
        let states = self
            .plugin_manager()
            .map(|m| lock(&m.shared.states).clone())
            .unwrap_or_default();
        self.field_entries()
            .into_iter()
            .map(|e| {
                // The row names the run shown now.
                let g = e.layer.pick(at);
                FieldLayerInfo {
                    stopped: matches!(
                        states.get(&e.layer.publisher),
                        Some(PluginState::Stopped { .. } | PluginState::TurnedOff { .. })
                    ),
                    in_range_at_chart_time: g.in_range(at),
                    looks: looks_of(e.layer.quantity),
                    wash: has_wash(e.layer.quantity, e.look),
                    marks: has_marks(e.layer.quantity, e.look),
                    dataset: g.dataset.clone(),
                    source: g.source.clone(),
                    // The oldest on the chart: the row must not call it
                    // fresh while an old run of another area is drawn.
                    run_ms: e
                        .layer
                        .shown(at)
                        .iter()
                        .map(|s| s.run_ms)
                        .min()
                        .unwrap_or(g.run_ms),
                    valid_times: e.layer.steps(),
                    id: e.layer.id,
                    publisher: e.layer.publisher,
                    shown_by: e.shown_by,
                    quantity: e.layer.quantity,
                    level: e.layer.level,
                    on: e.on,
                    look: e.look,
                    generation: e.layer.generation,
                }
            })
            .collect()
    }

    /// Put a layer on the chart or take it off, as its plugin would with
    /// `fields.show`. For tests, which have no plugin to say so.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn set_field_layer(&self, id: &str, on: bool, look: FieldLook) -> Result<()> {
        let m = self.plugin_mgr()?;
        let entries = self.field_entries();
        let e = entries
            .iter()
            .find(|e| e.layer.id == id)
            .ok_or(EngineError::NotFound)?;
        if !looks_of(e.layer.quantity).contains(&look) {
            return Err(EngineError::InvalidInput(format!(
                "{:?} has no {} look",
                e.layer.quantity,
                look.as_str()
            )));
        }
        let publisher = e.layer.publisher.clone();
        let mine: Vec<String> = m
            .fields()
            .list(&publisher, false)
            .into_iter()
            .filter(|f| layer_id(&publisher, &f.meta.source, f.meta.quantity, f.meta.level) == id)
            .map(|f| f.id)
            .collect();
        let mut list = m.fields().shown_list(&publisher);
        list.retain(|(f, _)| !mine.contains(f));
        if on {
            list.extend(mine.into_iter().map(|f| (f, look)));
        }
        m.fields()
            .show(&publisher, &list, false)
            .map_err(|e| EngineError::InvalidInput(format!("{e:?}")))?;
        m.shared
            .inbox
            .push_ctl(super::supervisor::Cmd::FieldLayerChanged);
        Ok(())
    }

    /// The steps of the field layers that are on.
    pub(super) fn field_layer_steps(&self) -> Vec<i64> {
        self.field_entries()
            .into_iter()
            .filter(|e| e.on)
            .flat_map(|e| e.layer.steps())
            .collect()
    }

    /// One tile of a field layer at `time_ms` (the chart time the caller
    /// showed when it asked; the tile is drawn at exactly that time, never
    /// at a chart time that has moved on since): a draw list (colour
    /// ids index [`Engine::plugin_palette`]) or a PNG. `None`: the layer is
    /// off or not there, `time_ms` is outside the field's steps, there
    /// is no data in the tile, or the tile took over its 500 ms (it is then
    /// logged and not cached). Made on the plugin tile workers; never under
    /// `core`.
    #[allow(clippy::too_many_arguments)]
    pub fn field_tile(
        &self,
        layer: &str,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        mode: ColourMode,
        time_ms: i64,
    ) -> Result<Option<FieldTile>> {
        // Shading's own tile is its wash; every other look's is its marks.
        let shading = self
            .field_entries()
            .iter()
            .any(|e| e.layer.id == layer && e.look == FieldLook::Shading);
        if shading {
            self.field_wash_tile(layer, z, x, y, px_per_mm, mode, time_ms)
        } else {
            self.field_marks_tile(layer, z, x, y, px_per_mm, mode, time_ms)
        }
    }

    /// The wash of a field layer's tile, a PNG: as [`Engine::field_tile`],
    /// for a look that has one ([`has_wash`]).
    #[allow(clippy::too_many_arguments)]
    pub fn field_wash_tile(
        &self,
        layer: &str,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        mode: ColourMode,
        time_ms: i64,
    ) -> Result<Option<FieldTile>> {
        self.tile_part(Part::Wash, layer, (z, x, y), px_per_mm, mode, time_ms)
    }

    /// The marks of a field layer's tile, a draw list whose colour ids index
    /// [`Engine::field_palette`]: as [`Engine::field_tile`], for a look that
    /// has marks ([`has_marks`]).
    #[allow(clippy::too_many_arguments)]
    pub fn field_marks_tile(
        &self,
        layer: &str,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        mode: ColourMode,
        time_ms: i64,
    ) -> Result<Option<FieldTile>> {
        self.tile_part(Part::Marks, layer, (z, x, y), px_per_mm, mode, time_ms)
    }

    /// The colour of deep water in `mode`, RGBA: what a key is drawn over.
    pub fn deep_water_colour(&self, mode: ColourMode) -> [u8; 4] {
        let [r, g, b, a] = dhruva_s52::Library::builtin().colour("DEPDW", mode);
        // The chart's night sea is a near black with a little of each.
        if mode == ColourMode::Night {
            return [r, 0, 0, a];
        }
        [r, g, b, a]
    }

    /// The colours of the marks' draw lists in `mode`, RGBA.
    pub fn field_palette(&self, mode: ColourMode) -> Vec<u8> {
        glyphs::palette(mode).into_iter().flatten().collect()
    }

    /// The sizes the marks are made with, from the app's theme.
    pub fn set_field_mark_sizes(&self, sizes: MarkSizes) {
        if let Some(m) = self.plugin_manager() {
            m.shared.field_render.set_sizes(sizes);
        }
    }

    /// The sprites of every mark in `mode` at the sizes set, `scale` pixels
    /// to a logical one.
    pub fn field_glyphs(&self, mode: ColourMode, scale: f32) -> Atlas {
        match self.plugin_manager() {
            Some(m) => m.shared.field_render.atlas(mode, scale),
            None => Arc::new(glyphs::atlas(mode, &MarkSizes::COMFORTABLE, scale)),
        }
    }

    pub(crate) fn field_mark_sizes(&self) -> MarkSizes {
        self.plugin_manager()
            .map_or(MarkSizes::COMFORTABLE, |m| m.shared.field_render.sizes())
    }

    fn tile_part(
        &self,
        part: Part,
        layer: &str,
        (z, x, y): (u8, u32, u32),
        px_per_mm: f32,
        mode: ColourMode,
        time_ms: i64,
    ) -> Result<Option<FieldTile>> {
        let tile = checked_tile(z, x, y)?;
        let Some(m) = self.plugin_manager() else {
            return Ok(None);
        };
        let at_ms = time_ms;
        let Some(e) = self
            .field_entries()
            .into_iter()
            .find(|e| e.layer.id == layer)
        else {
            return Ok(None);
        };
        // The runs shown at the time asked that reach the tile.
        let grown = part == Part::Marks;
        let runs: Vec<Shown> = e
            .layer
            .shown(at_ms)
            .into_iter()
            .filter(|g| g.touches(tile, grown))
            .filter_map(Shown::of)
            .collect();
        let drawn = match part {
            Part::Wash => has_wash(e.layer.quantity, e.look),
            Part::Marks => has_marks(e.layer.quantity, e.look),
        };
        if !e.on || !drawn || runs.is_empty() {
            return Ok(None);
        }
        let ppm = sane_ppm(px_per_mm);
        let key = Key {
            layer: layer.to_string(),
            generation: e.layer.generation,
            look: e.look,
            part,
            sizes: m.shared.field_render.sizes().bits(),
            time_ms: at_ms,
            tile: (z, x, y),
            ppm_bits: ppm.to_bits(),
            mode: mode as u8,
        };
        let wrap = |b: Arc<Vec<u8>>| match part {
            Part::Wash => FieldTile::Png(b),
            Part::Marks => FieldTile::DrawList(b),
        };
        if let Some(hit) = m.shared.field_render.get(&key) {
            return Ok((!hit.is_empty()).then(|| wrap(hit)));
        }
        let budget = m.shared.layers.budget();
        let (tx, rx) = channel::<std::result::Result<(Arc<Vec<u8>>, bool), Over>>();
        let shared = m.shared.clone();
        let store = m.fields().clone();
        let quantity = e.layer.quantity;
        let look = e.look;
        let sizes = m.shared.field_render.sizes();
        let job_key = key;
        let job = Box::new(move || {
            let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                render(
                    &store,
                    &runs,
                    quantity,
                    look,
                    part,
                    sizes,
                    tile,
                    ppm,
                    mode,
                    at_ms,
                    Instant::now() + budget,
                )
            }));
            let out = match built {
                Ok(Ok((bytes, capped))) => {
                    let bytes = Arc::new(bytes);
                    shared.field_render.put(job_key, bytes.clone());
                    Ok((bytes, capped))
                }
                // Over budget, a failed read or a panic: nothing cached.
                Ok(Err(o)) => Err(o),
                Err(_) => Err(Over::Failed),
            };
            let _ = tx.send(out);
        });
        // A map that is scrolled asks for many tiles a second: the lines
        // go through the plugin log's rate limit, as the layers' do.
        let say = |line: String| {
            m.shared
                .layers
                .log_limited(&e.layer.publisher, &line, &|l| m.log_line(l));
        };
        if !m.shared.layers.submit(job) {
            say(format!(
                "dhruva: field layer {layer}: tile {z}/{x}/{y} skipped, tiling is busy"
            ));
            return Ok(None);
        }
        match rx.recv_timeout(budget + Duration::from_secs(2)) {
            Ok(Ok((bytes, capped))) => {
                if capped && m.shared.field_render.first_cap(layer) {
                    say(format!(
                        "dhruva: field layer {layer}: tile {z}/{x}/{y} cut short, it hit the work cap ({MAX_FIELD_TILE_ITEMS} items, {MAX_FIELD_TILE_VERTICES} vertices)"
                    ));
                }
                Ok((!bytes.is_empty()).then(|| wrap(bytes)))
            }
            Ok(Err(Over::Time)) | Err(_) => {
                say(format!(
                    "dhruva: field layer {layer}: tile {z}/{x}/{y} left out, it took over {} ms",
                    budget.as_millis()
                ));
                Ok(None)
            }
            Ok(Err(Over::Failed)) => {
                say(format!(
                    "dhruva: field layer {layer}: tile {z}/{x}/{y} left out, the field could not be read"
                ));
                Ok(None)
            }
        }
    }

    /// Entries and bytes of the field tile cache. Test hook.
    #[doc(hidden)]
    #[cfg(feature = "test-hooks")]
    pub fn field_cache_stats(&self) -> (usize, usize) {
        self.plugin_manager()
            .map_or((0, 0), |m| m.shared.field_render.stats())
    }

    /// Change the field tile cache's bound. Test hook.
    #[doc(hidden)]
    #[cfg(feature = "test-hooks")]
    pub fn plugin_test_field_cache_cap(&self, bytes: usize) {
        if let Some(m) = self.plugin_manager() {
            m.shared.field_render.set_cap(bytes);
        }
    }

    /// Entries of the plugin layers' draw-list cache. Test hook.
    #[doc(hidden)]
    #[cfg(feature = "test-hooks")]
    pub fn plugin_layer_cache_entries(&self) -> usize {
        self.plugin_manager()
            .map_or(0, |m| m.shared.layers.cache_entries())
    }
}

/// Why a tile was not made.
enum Over {
    Time,
    Failed,
}

/// The density a tile is made with: a bad value is the app's default,
/// within the range the chart builder keeps.
fn sane_ppm(v: f32) -> f32 {
    let v = if v.is_finite() && v > 0.0 {
        v
    } else {
        LOGICAL_PX_PER_MM
    };
    v.clamp(0.5, 50.0)
}

/// Pixels between labels of the `numbers` look at `px_per_mm`.
pub fn numbers_spacing_px(px_per_mm: f32) -> u32 {
    ((NUMBERS_SPACING_MM * sane_ppm(px_per_mm)).round() as u32).max(16)
}

// ---------------------------------------------------------------- drawing

/// Make a tile's bytes (empty for nothing to draw).
#[allow(clippy::too_many_arguments)]
fn render(
    store: &FieldStore,
    runs: &[Shown],
    q: FieldQuantity,
    look: FieldLook,
    part: Part,
    sizes: MarkSizes,
    tile: TileId,
    ppm: f32,
    mode: ColourMode,
    at_ms: i64,
    deadline: Instant,
) -> std::result::Result<(Vec<u8>, bool), Over> {
    let job = Job {
        store,
        runs,
        q,
        tile,
        ppm,
        sizes,
        at_ms,
        deadline,
    };
    if part == Part::Wash {
        return shaded(store, runs, q, tile, mode, at_ms, deadline).map(|b| (b, false));
    }
    // Every drawn look writes into one sink: the cap and the deadline.
    let mut sink = Sink::for_tile(deadline);
    match look {
        FieldLook::Numbers => numbers(&job, &mut sink)?,
        FieldLook::Barbs => barbs::tile(&job, &mut sink)?,
        FieldLook::Arrows => arrows::tile(&job, &mut sink)?,
        FieldLook::Isolines => isolines::tile(&job, isolines::Spacing::Standard, &mut sink)?,
        FieldLook::IsolinesFine => isolines::tile(&job, isolines::Spacing::Fine, &mut sink)?,
        // The marks over a wash.
        FieldLook::Shading if q == FieldQuantity::CurrentMps => arrows::tile(&job, &mut sink)?,
        FieldLook::Shading => {
            gale::tile(&job, &mut sink)?;
            barbs::tile(&job, &mut sink)?;
        }
    }
    sink.finish()
}

/// One run that is drawn on a tile.
struct Shown {
    /// The field: the store joins the two antimeridian parts itself.
    id: String,
    /// The wave period that goes with a wave direction ([`Group::aux`]).
    aux: Option<String>,
    areas: Vec<Bbox>,
}

impl Shown {
    fn of(g: &Group) -> Option<Shown> {
        Some(Shown {
            id: g.ids.first()?.1.clone(),
            aux: g.aux.clone(),
            areas: g.areas.clone(),
        })
    }
}

fn has_point(areas: &[Bbox], lat: f64, lon: f64) -> bool {
    areas.iter().any(|a| {
        (a.south_deg..=a.north_deg).contains(&lat)
            && ((a.west_deg..=a.east_deg).contains(&lon) || (lon == 180.0 && a.west_deg == -180.0))
    })
}

/// The values at points (lat, lon), `comps` for each, from the first of
/// `runs` (newest first) that has the point in its area; NaN where none
/// has, or where that one has no data. `field` is the field of a run that
/// is read; a run with none gives NaN. So does one that cannot be read, if
/// the field is `optional`: it must not blank the other runs.
fn sample_shown(
    store: &FieldStore,
    runs: &[Shown],
    field: fn(&Shown) -> Option<&String>,
    optional: bool,
    comps: usize,
    points: &[(f64, f64)],
    at_ms: i64,
) -> std::result::Result<Vec<f32>, Over> {
    let mut out = vec![f32::NAN; points.len() * comps];
    let mut left: Vec<usize> = (0..points.len()).collect();
    for run in runs {
        let (here, rest): (Vec<usize>, Vec<usize>) = left
            .into_iter()
            .partition(|&i| has_point(&run.areas, points[i].0, points[i].1));
        left = rest;
        let Some(id) = field(run).filter(|_| !here.is_empty()) else {
            continue;
        };
        let at: Vec<(f64, f64)> = here.iter().map(|&i| points[i]).collect();
        let got = match store.sample(std::slice::from_ref(id), &at, at_ms) {
            Ok(v) => v,
            Err(_) if optional => continue,
            Err(_) => return Err(Over::Failed),
        };
        let values = got.first().ok_or(Over::Failed)?;
        if values.len() != at.len() * comps {
            return Err(Over::Failed);
        }
        for (&i, v) in here.iter().zip(values.chunks_exact(comps)) {
            out[i * comps..(i + 1) * comps].copy_from_slice(v);
        }
    }
    Ok(out)
}

/// What a tile of a drawn look is made from.
struct Job<'a> {
    store: &'a FieldStore,
    /// The runs that reach the tile, newest first.
    runs: &'a [Shown],
    q: FieldQuantity,
    tile: TileId,
    ppm: f32,
    sizes: MarkSizes,
    at_ms: i64,
    deadline: Instant,
}

impl Job<'_> {
    /// The field's values at points (lat, lon), `comps` for each, in chunks
    /// the store accepts; NaN where there is no data.
    fn sample(&self, points: &[(f64, f64)]) -> std::result::Result<Vec<f32>, Over> {
        self.sample_field(|r| Some(&r.id), false, self.q.components(), points)
    }

    /// The wave periods that go with a wave direction, at points: NaN where
    /// there is none or it cannot be read (the arrows have a length for it).
    fn sample_aux(&self, points: &[(f64, f64)]) -> std::result::Result<Vec<f32>, Over> {
        self.sample_field(|r| r.aux.as_ref(), true, 1, points)
    }

    fn sample_field(
        &self,
        field: fn(&Shown) -> Option<&String>,
        optional: bool,
        comps: usize,
        points: &[(f64, f64)],
    ) -> std::result::Result<Vec<f32>, Over> {
        let mut out = Vec::with_capacity(points.len() * comps);
        for chunk in points.chunks(SAMPLE_POINTS) {
            let values = sample_shown(
                self.store, self.runs, field, optional, comps, chunk, self.at_ms,
            )?;
            out.extend_from_slice(&values);
            self.check_time()?;
        }
        Ok(out)
    }

    fn check_time(&self) -> std::result::Result<(), Over> {
        if Instant::now() >= self.deadline {
            Err(Over::Time)
        } else {
            Ok(())
        }
    }
}

/// A lattice step near `target` px that divides the world's width at
/// zoom `z`, so the lattice is the same on both sides of 180°.
fn world_step(target: f32, z: u8) -> f64 {
    let size = 256.0 * (1u64 << z) as f64;
    size / (size / f64::from(target.max(1.0))).round().max(1.0)
}

/// Points of the lattice of `step` px that is fixed on the world: centres
/// at `(k + ½) · step` that lie in the tile grown by `margin` px
/// (half-open on the right and bottom). As (world x, world y). The
/// lattice wraps at 180°: `x` may be left of 0 or right of the world's
/// width, which is where a glyph that is drawn in the tile there is; sample
/// at `x.rem_euclid(world width)`. North and south it stops at the world.
fn lattice(tile: TileId, step: f64, margin: f64) -> Vec<(f64, f64)> {
    let size = 256.0 * (1u64 << tile.z) as f64;
    let (tx0, ty0) = (f64::from(tile.x) * 256.0, f64::from(tile.y) * 256.0);
    let first = |t0: f64| (((t0 - margin) / step) - 0.5).ceil() as i64;
    let mut out = Vec::new();
    let mut ky = first(ty0);
    while (ky as f64 + 0.5) * step < ty0 + 256.0 + margin {
        let wy = (ky as f64 + 0.5) * step;
        if (0.0..size).contains(&wy) {
            let mut kx = first(tx0);
            while (kx as f64 + 0.5) * step < tx0 + 256.0 + margin {
                out.push(((kx as f64 + 0.5) * step, wy));
                kx += 1;
            }
        }
        ky += 1;
    }
    out
}

/// The points of the barbs or arrows of a tile: the [`lattice`], and for a
/// run whose area no lattice point of this zoom falls in, the middle of
/// its area, so a small field shows at any zoom. It is worked out over
/// the whole world, so every tile the glyph reaches has the same one.
fn glyph_points(job: &Job, step: f64, margin: f64) -> Vec<(f64, f64)> {
    let z = job.tile.z;
    let size = 256.0 * (1u64 << z) as f64;
    let (tx0, ty0) = (f64::from(job.tile.x) * 256.0, f64::from(job.tile.y) * 256.0);
    // Is there a lattice point between `lo` and `hi`?
    let hit = |lo: f64, hi: f64| ((lo / step - 0.5).ceil() + 0.5) * step <= hi;
    let px = |lat: f64, lon: f64| lonlat_to_world_px(LatLon { lat, lon }, z);
    let mut out = lattice(job.tile, step, margin);
    for run in job.runs {
        // The parts of a run either side of 180° are one field.
        let boxes = run.areas.iter().map(|a| {
            let (w, n) = px(a.north_deg, a.west_deg);
            let (e, s) = px(a.south_deg, a.east_deg);
            (w, n, e.max(w), s.max(n))
        });
        if boxes.clone().any(|(w, n, e, s)| hit(w, e) && hit(n, s)) {
            continue;
        }
        let size_of = |b: &(f64, f64, f64, f64)| (b.2 - b.0) * (b.3 - b.1);
        let Some((w, n, e, s)) = boxes.max_by(|a, b| size_of(a).total_cmp(&size_of(b))) else {
            continue;
        };
        let (cx, cy) = ((w + e) / 2.0, (n + s) / 2.0);
        for x in [cx - size, cx, cx + size] {
            if (tx0 - margin..tx0 + 256.0 + margin).contains(&x)
                && (ty0 - margin..ty0 + 256.0 + margin).contains(&cy)
                && !out.contains(&(x, cy))
            {
                out.push((x, cy));
            }
        }
    }
    out
}

/// Latitude and longitude of a world pixel whose x may be off the world
/// (it wraps).
fn lat_lon(wx: f64, wy: f64, z: u8) -> (f64, f64) {
    let size = 256.0 * (1u64 << z) as f64;
    let p = world_px_to_lonlat(wx.rem_euclid(size), wy, z);
    (p.lat, p.lon)
}

/// A world pixel as a point of a tile's draw list (16 units to a pixel).
fn tile_units(tile: TileId, wx: f64, wy: f64) -> [f32; 2] {
    [
        ((wx - f64::from(tile.x) * 256.0) * 16.0) as f32,
        ((wy - f64::from(tile.y) * 256.0) * 16.0) as f32,
    ]
}

/// The width of a thin line at `ppm`, in pixels.
fn line_px(ppm: f32) -> f32 {
    (0.35 * ppm).clamp(1.2, 4.0)
}

/// The display value of one sampled point: speed for a vector.
fn display_of(q: FieldQuantity, values: &[f32]) -> f32 {
    let raw = if q.is_vector() {
        values[0].hypot(values[1])
    } else {
        values[0]
    };
    ramps::to_display(q, raw)
}

fn shaded(
    store: &FieldStore,
    runs: &[Shown],
    q: FieldQuantity,
    tile: TileId,
    mode: ColourMode,
    at_ms: i64,
    deadline: Instant,
) -> std::result::Result<Vec<u8>, Over> {
    use shading::{BLOCK_PX, BLOCKS};
    let wash = wash::wash(q, mode);
    let Some(ramp) = ramps::ramp(q, mode) else {
        return Ok(Vec::new());
    };
    // A wash is blended between the block centres, so it needs one more
    // block beyond each side.
    let side = if wash.is_some() {
        shading::WASH_SIDE
    } else {
        BLOCKS
    };
    let margin = f64::from(BLOCK_PX) * ((side - BLOCKS) / 2) as f64;
    let (tx0, ty0) = (
        f64::from(tile.x) * 256.0 - margin,
        f64::from(tile.y) * 256.0 - margin,
    );
    let comps = q.components();
    let mut blocks = vec![f32::NAN; side * side];
    let half = f64::from(BLOCK_PX) / 2.0;
    let chunk = SAMPLE_CHUNK_ROWS * BLOCKS / side;
    for row0 in (0..side).step_by(chunk) {
        let rows = chunk.min(side - row0);
        let mut points = Vec::with_capacity(rows * side);
        for r in row0..row0 + rows {
            let wy = ty0 + (r as f64) * f64::from(BLOCK_PX) + half;
            for c in 0..side {
                let wx = tx0 + (c as f64) * f64::from(BLOCK_PX) + half;
                points.push(lat_lon(wx, wy, tile.z));
            }
        }
        let values = sample_shown(store, runs, |r| Some(&r.id), false, comps, &points, at_ms)?;
        for (i, v) in values.chunks_exact(comps).enumerate() {
            let d = display_of(q, v);
            blocks[row0 * side + i] = if ramps::is_sane(q, d) { d } else { f32::NAN };
        }
        if Instant::now() >= deadline {
            return Err(Over::Time);
        }
    }
    match &wash {
        Some(w) => shading::shade_wash(&blocks, w),
        None => shading::shade(&blocks, &ramp, mode),
    }
    .map(Option::unwrap_or_default)
    .map_err(|_| Over::Failed)
}

fn numbers(job: &Job, sink: &mut Sink) -> std::result::Result<(), Over> {
    let (q, tile, ppm) = (job.q, job.tile, job.ppm);
    let step = f64::from(numbers_spacing_px(ppm));
    let size = 256.0 * (1u64 << tile.z) as f64;
    let (tx0, ty0) = (f64::from(tile.x) * 256.0, f64::from(tile.y) * 256.0);
    // The lattice is fixed on the world, so every tile has its own points
    // and neighbours agree.
    let first = |t0: f64| ((t0 / step) - 0.5).ceil() as i64;
    let mut at = Vec::new();
    let mut points = Vec::new();
    let mut ky = first(ty0);
    while (ky as f64 + 0.5) * step < ty0 + 256.0 {
        let wy = (ky as f64 + 0.5) * step;
        let mut kx = first(tx0);
        while (kx as f64 + 0.5) * step < tx0 + 256.0 {
            let wx = (kx as f64 + 0.5) * step;
            if (0.0..size).contains(&wx) && (0.0..size).contains(&wy) {
                points.push(lat_lon(wx, wy, tile.z));
                at.push([((wx - tx0) * 16.0) as f32, ((wy - ty0) * 16.0) as f32]);
            }
            kx += 1;
        }
        ky += 1;
    }
    if points.is_empty() {
        return Ok(());
    }
    let values = job.sample(&points)?;
    let comps = q.components();
    let size_px = (NUMBERS_TEXT_MM * ppm).clamp(9.0, 24.0);
    for (v, at) in values.chunks_exact(comps).zip(at) {
        // A value out of any sane range is not written.
        let Some(text) = ramps::number_text(q, display_of(q, v)) else {
            continue;
        };
        let item = DrawItem::Text {
            text,
            at,
            offset_px: [0.0, 0.0],
            size_px,
            colour: TEXT_COLOUR,
            hjust: 1,
            vjust: 2,
            important: false,
        };
        if !sink.push(item) {
            break;
        }
    }
    Ok(())
}
