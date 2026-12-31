// SPDX-License-Identifier: GPL-3.0-or-later

//! The `chart-query` service (spec §7.5, design §6 of chart queries): land and depth
//! checks along segments, the safety mask and the safety depth, over the
//! charts on the device.
//!
//! # What it answers
//!
//! The rules are those of `chart-query` in `host.wit`. In short: each
//! segment follows the shorter great-circle arc; the path is walked finely
//! enough that no land or danger within the clearance is stepped over; each
//! place is judged by the finest vector chart that covers it (an ENC, then
//! CM93), with the chart's own shapes; where no vector chart covers, the
//! base map's land gets a berth of at least 2 nm and the water is `unknown`.
//! Nothing is `clear` by default: water is clear only when a depth area at
//! least as deep as asked covers it, and no land, danger, gap in the chart
//! or uncharted place lies within the clearance.
//!
//! # How
//!
//! Hazards are cut per Web Mercator tile ([`tile`]), each cell's shapes cut
//! to the part of the tile the cell is judged by. A tile is built once and
//! kept in a cache bounded by bytes ([`TILE_CACHE_BYTES`]) and entries. A
//! call looks up the distance from a point to a hazard set in the tiles its
//! reach touches, on a grid over the edges.
//!
//! A finished safety mask is kept too ([`answers`]), because a plugin that
//! compares several routes asks for the same blocks again for each, and for
//! the next search nearby. The kept mask is given back only when exactly
//! the same is asked again: the same area, cell size, least depth and
//! clearance, to the last bit, on the same charts. The charts are told apart
//! by their generation ([`ChartData::generation`]: a scan's new catalog,
//! CM93 offsets), and a new one empties all that is kept. A mask during
//! whose working out the generation moved is not kept, and neither is
//! anything but a complete answer. Hidden charts and chart groups do not
//! matter to `chart-query`, and the chart's safety depth reaches a mask only
//! as the least depth asked. Nor is a mask kept that used a tile built
//! while something could not be read ([`ChartData::load_failures`]): a later
//! try may read it. (A base map read that fails cannot be told apart from
//! empty water, so it is not seen here.) A kept mask costs no chart work, so
//! it is given even when the CPU budget is spent. It is bounded by bytes
//! ([`MASK_CACHE_BYTES`]) and entries. Segment answers are never kept: the
//! final check of a route reads the charts.
//!
//! # Where it runs
//!
//! On the plugin chart worker (see the supervisor): never under `core` and
//! never on an alarm path. A call has a deadline ([`CALL_DEADLINE`]) and the
//! whole service a CPU budget ([`CpuBudget`]); one that cannot finish in
//! time or budget answers `busy` and never a partial answer. The tiles it
//! built stay in the cache, so a retry is quicker.
//!
//! Chart data that cannot be read never panics the service: a cell that
//! fails is skipped and its area counts as not covered.

mod answers;
mod geom;
mod source;
mod tile;

pub use source::{CellRef, ChartData, cm93_rank, enc_rank};

use answers::{MaskCache, MaskKey};
use dhruva_core::{LatLon, lonlat_to_world_px};
use dhruva_plugin_protocol::{
    ChartOptions, ChartSegment, HostError, LatLon as PLatLon, MAX_CHECK_SEGMENTS, MaskArea,
    SafetyGrid, SegmentClass, SegmentResult, check_chart_options, check_chart_position,
    check_mask_request,
};
use geom::{Arc, DEG_M, EARTH_RADIUS_M, M_PER_NM};
use std::collections::HashMap;
use std::sync::{Arc as Shared, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tile::{TILE_ZOOM, TileHaz, build_tile};

/// Most bytes of tile shapes the cache holds.
pub const TILE_CACHE_BYTES: usize = 96 << 20;
/// Most tiles the cache holds.
pub const TILE_CACHE_ENTRIES: usize = 2048;
/// Most bytes of tiles one call holds at once outside the cache.
pub const CALL_TILE_BYTES: usize = 32 << 20;
/// Most bytes of finished safety masks kept, cells and bookkeeping. One
/// mask over a quarter of this is not kept.
pub const MASK_CACHE_BYTES: usize = 4 << 20;
/// Most finished safety masks kept.
pub const MASK_CACHE_ENTRIES: usize = 4096;
/// The time one call may take before it answers `busy`.
pub const CALL_DEADLINE: Duration = Duration::from_secs(8);
/// The least berth kept off base-map land, metres (2 nm).
pub const BASE_MAP_BERTH_MIN_M: f64 = 2.0 * M_PER_NM;
/// The smallest step along a path, metres.
const MIN_STEP_M: f64 = 1.0;
/// Every reach (clearance or berth) is taken as this much larger, metres: a
/// step is never smaller than [`MIN_STEP_M`], so a path can lie half a step
/// from a sample, and a rock with clearance 0 would fall between samples.
/// The distances themselves are never over-stated (see `geom`).
const REACH_SLACK_M: f64 = 1.0;
/// How far past its reach a distance is looked for, so the step along an
/// empty stretch is long.
const CAP_EXTRA_M: f64 = 3000.0;
/// Most tiles one distance query may touch (a clearance of hundreds of
/// miles is `too-large`).
const MAX_TILES_PER_QUERY: i64 = 1024;
/// The Web Mercator limit: beyond it there are no tiles, and a place there is
/// not charted.
const MAX_TILE_LAT: f64 = 85.0;

// The cell values of the WIT (`mask-cell`). `check` is 0, so a zeroed byte
// is the cautious value.
const CHECK: u8 = 0;
const LAND: u8 = 1;
const OPEN: u8 = 2;
const OPEN_UNCHARTED: u8 = 3;

/// The limits of a [`ChartQuery`]; the defaults are the real ones. A test
/// makes them small.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The time one call may take.
    pub call_deadline: Duration,
    /// The CPU time (wall time on the worker) the service may spend at once,
    /// in milliseconds, and how fast it comes back.
    pub budget_burst_ms: f64,
    pub budget_refill_ms_per_s: f64,
    /// Most bytes of tiles one call holds at once, apart from the cache.
    pub call_tile_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            call_deadline: CALL_DEADLINE,
            // One core, 60% of the time on average, with a burst: a batch of
            // 10,000 segments in a cold cache may take seconds.
            budget_burst_ms: 4000.0,
            budget_refill_ms_per_s: 600.0,
            call_tile_bytes: CALL_TILE_BYTES,
        }
    }
}

/// The CPU budget of the service: a bucket of milliseconds that refills at
/// a steady rate. A call may start while it is above 0 and is charged what
/// it used (so it can go below 0: the next calls wait, answered `busy`,
/// until it is paid back).
pub struct CpuBudget {
    st: Mutex<(f64, Instant)>,
    limits: Limits,
}

impl CpuBudget {
    fn new(limits: Limits) -> CpuBudget {
        CpuBudget {
            st: Mutex::new((limits.budget_burst_ms, Instant::now())),
            limits,
        }
    }

    fn refill(&self, st: &mut (f64, Instant)) {
        let now = Instant::now();
        let secs = now.duration_since(st.1).as_secs_f64();
        st.0 = (st.0 + secs * self.limits.budget_refill_ms_per_s).min(self.limits.budget_burst_ms);
        st.1 = now;
    }

    /// May a call start now?
    fn admit(&self) -> bool {
        let mut st = lock(&self.st);
        self.refill(&mut st);
        st.0 > 0.0
    }

    fn charge(&self, spent: Duration) {
        let mut st = lock(&self.st);
        self.refill(&mut st);
        st.0 -= spent.as_secs_f64() * 1000.0;
    }

    /// Milliseconds left (for tests).
    pub fn left_ms(&self) -> f64 {
        let mut st = lock(&self.st);
        self.refill(&mut st);
        st.0
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Held {
    haz: Shared<TileHaz>,
    generation: u64,
    bytes: usize,
    used: u64,
}

#[derive(Default)]
struct TileCache {
    map: HashMap<(u32, u32), Held>,
    bytes: usize,
    tick: u64,
}

impl TileCache {
    fn get(&mut self, key: (u32, u32), generation: u64) -> Option<Shared<TileHaz>> {
        self.tick += 1;
        let tick = self.tick;
        match self.map.get_mut(&key) {
            Some(h) if h.generation == generation => {
                h.used = tick;
                Some(h.haz.clone())
            }
            Some(_) => {
                let h = self.map.remove(&key)?;
                self.bytes -= h.bytes;
                None
            }
            None => None,
        }
    }

    fn put(&mut self, key: (u32, u32), generation: u64, haz: Shared<TileHaz>) {
        self.tick += 1;
        let bytes = haz.bytes();
        if let Some(old) = self.map.remove(&key) {
            self.bytes -= old.bytes;
        }
        self.map.insert(
            key,
            Held {
                haz,
                generation,
                bytes,
                used: self.tick,
            },
        );
        self.bytes += bytes;
        // Least recently used first; the tile just put stays.
        while (self.bytes > TILE_CACHE_BYTES || self.map.len() > TILE_CACHE_ENTRIES)
            && self.map.len() > 1
        {
            let oldest = self
                .map
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, h)| h.used)
                .map(|(k, _)| *k);
            let Some(k) = oldest else { break };
            if let Some(h) = self.map.remove(&k) {
                self.bytes -= h.bytes;
            }
        }
    }
}

/// The service. One per engine; any number of threads may call it.
pub struct ChartQuery {
    data: Shared<dyn ChartData>,
    cache: Mutex<TileCache>,
    answers: Mutex<MaskCache>,
    budget: CpuBudget,
    limits: Limits,
    /// Tiles built, for tests.
    built: std::sync::atomic::AtomicU64,
    /// The most tile bytes one call has held at once, for tests.
    peak_view: std::sync::atomic::AtomicUsize,
}

/// What each class of hazard is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Land,
    Base,
    Shallow,
    Gap,
    Uncovered,
}

impl ChartQuery {
    pub fn new(data: Shared<dyn ChartData>) -> ChartQuery {
        ChartQuery::with_limits(data, Limits::default())
    }

    pub fn with_limits(data: Shared<dyn ChartData>, limits: Limits) -> ChartQuery {
        ChartQuery {
            data,
            cache: Mutex::new(TileCache::default()),
            answers: Mutex::new(MaskCache::default()),
            budget: CpuBudget::new(limits),
            limits,
            built: std::sync::atomic::AtomicU64::new(0),
            peak_view: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// The chart's S-52 safety depth in metres.
    pub fn safety_depth_m(&self) -> f64 {
        self.data.safety_depth_m()
    }

    pub fn budget(&self) -> &CpuBudget {
        &self.budget
    }

    /// Tiles built so far (tests).
    pub fn tiles_built(&self) -> u64 {
        self.built.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The most tile bytes any one call has held (tests).
    pub fn peak_call_tile_bytes(&self) -> usize {
        self.peak_view.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Finished safety masks held now (tests).
    pub fn mask_answers_held(&self) -> usize {
        lock(&self.answers).len()
    }

    /// Bytes of finished safety masks held now (tests).
    pub fn mask_answer_bytes(&self) -> usize {
        lock(&self.answers).bytes()
    }

    /// Tiles held now (tests).
    pub fn tiles_held(&self) -> usize {
        lock(&self.cache).map.len()
    }

    /// Bytes of tiles held now (tests).
    pub fn tile_bytes(&self) -> usize {
        lock(&self.cache).bytes
    }

    /// Checks up to 10,000 segments: exactly one result each, in order.
    pub fn check_segments(
        &self,
        segments: &[ChartSegment],
        options: &ChartOptions,
    ) -> Result<Vec<SegmentResult>, HostError> {
        check_chart_options(options)?;
        if segments.len() > MAX_CHECK_SEGMENTS {
            return Err(HostError::TooLarge);
        }
        for (i, s) in segments.iter().enumerate() {
            check_chart_position(&s.from, &format!("segment {i} from"))?;
            check_chart_position(&s.to, &format!("segment {i} to"))?;
        }
        self.run(options, |v| {
            segments
                .iter()
                .enumerate()
                .map(|(i, s)| v.check_one(s, i))
                .collect()
        })
    }

    /// A safety mask over `area`: the one kept for exactly this question on
    /// these charts, or worked out now.
    pub fn safety_mask(
        &self,
        area: &MaskArea,
        cell_deg: f64,
        options: &ChartOptions,
    ) -> Result<SafetyGrid, HostError> {
        let shape = check_mask_request(area, cell_deg, options)?;
        let (columns, rows) = (shape.columns, shape.rows);
        let east_u = shape.east_unwrapped_deg;
        let key = MaskKey::new(area, cell_deg, options);
        // The generation is read without the lock held: it takes the
        // engine's chart locks.
        let now = self.data.generation();
        if let Some(grid) = lock(&self.answers).get(&key, now) {
            return Ok(grid);
        }
        let (mut began, mut incomplete) = (0, false);
        let grid = self.run(options, |v| {
            began = v.generation;
            let n = u64::from(columns) * u64::from(rows);
            // All zero is all `check`; the spare bits of the last byte stay 0.
            let mut cells = vec![CHECK; usize::try_from(n.div_ceil(4)).unwrap_or(0)];
            for r in 0..rows {
                for c in 0..columns {
                    let north = area.north_deg - f64::from(r) * cell_deg;
                    let south = north - cell_deg;
                    let west = area.west_deg + f64::from(c) * cell_deg;
                    let east = west + cell_deg;
                    let sticks_out = south < area.south_deg - 1e-12 || east > east_u + 1e-12;
                    let value = if sticks_out {
                        CHECK
                    } else {
                        v.classify_cell(south, west, north, east)?
                    };
                    let i = (u64::from(r) * u64::from(columns) + u64::from(c)) as usize;
                    cells[i / 4] |= value << ((i % 4) * 2);
                }
            }
            incomplete = v.incomplete;
            Ok(SafetyGrid {
                area: *area,
                cell_deg,
                columns,
                rows,
                cells,
            })
        })?;
        // Charts that changed meanwhile may have given a mix of old and new.
        if !incomplete && self.data.generation() == began {
            lock(&self.answers).put(key, began, &grid);
        }
        Ok(grid)
    }

    /// Runs `f` with a view of the charts, under the CPU budget and the call
    /// deadline. Over either: `busy`.
    fn run<T>(
        &self,
        options: &ChartOptions,
        f: impl FnOnce(&mut View<'_>) -> Result<T, HostError>,
    ) -> Result<T, HostError> {
        if !self.budget.admit() {
            return Err(HostError::Busy);
        }
        let started = Instant::now();
        let mut view = View {
            svc: self,
            generation: self.data.generation(),
            tiles: HashMap::new(),
            incomplete: false,
            held_bytes: 0,
            deadline: started + self.limits.call_deadline,
            cl: options.clearance_m,
            berth: BASE_MAP_BERTH_MIN_M.max(options.clearance_m),
            min_depth: options.min_depth_m,
        };
        // A bug in the shapes must never take the worker down.
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut view)))
            .unwrap_or_else(|_| Err(HostError::Failed("the chart check failed".into())));
        self.budget.charge(started.elapsed());
        out
    }

    /// The tile `(x, y)`, from the cache or built.
    fn tile(&self, x: u32, y: u32, generation: u64) -> Shared<TileHaz> {
        if let Some(t) = lock(&self.cache).get((x, y), generation) {
            return t;
        }
        // Built without the lock held: other calls go on meanwhile. A load
        // that fails on another thread marks this tile too: the safe side.
        let failures = self.data.load_failures();
        let mut haz = build_tile(&*self.data, dhruva_core::TileId { z: TILE_ZOOM, x, y });
        haz.incomplete |= self.data.load_failures() != failures;
        let haz = Shared::new(haz);
        self.built
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        lock(&self.cache).put((x, y), generation, haz.clone());
        haz
    }
}

/// One call's look at the charts: the tiles it has used.
struct View<'a> {
    svc: &'a ChartQuery,
    generation: u64,
    tiles: HashMap<(u32, u32), Shared<TileHaz>>,
    /// A tile it used was built while something could not be read.
    incomplete: bool,
    /// The bytes of `tiles`; past `Limits::call_tile_bytes` the map is let
    /// go (the cache still has what it has room for), so one call never
    /// holds more than the cap and a tile.
    held_bytes: usize,
    deadline: Instant,
    cl: f64,
    berth: f64,
    min_depth: f64,
}

/// A tile's longitude at its middle.
fn tile_mid_lon(x: u32) -> f64 {
    let n = f64::from(1u32 << TILE_ZOOM);
    -180.0 + (f64::from(x) + 0.5) * 360.0 / n
}

impl View<'_> {
    fn out_of_time(&self) -> Result<(), HostError> {
        if Instant::now() > self.deadline {
            Err(HostError::Busy)
        } else {
            Ok(())
        }
    }

    fn tile(&mut self, x: u32, y: u32) -> Result<Shared<TileHaz>, HostError> {
        if let Some(t) = self.tiles.get(&(x, y)) {
            return Ok(t.clone());
        }
        self.out_of_time()?;
        let t = self.svc.tile(x, y, self.generation);
        self.incomplete |= t.incomplete;
        let bytes = t.bytes();
        if self.held_bytes + bytes > self.svc.limits.call_tile_bytes {
            self.tiles.clear();
            self.held_bytes = 0;
        }
        self.tiles.insert((x, y), t.clone());
        self.held_bytes += bytes;
        self.svc
            .peak_view
            .fetch_max(self.held_bytes, std::sync::atomic::Ordering::Relaxed);
        Ok(t)
    }

    /// The tiles `(x, y)` a disk of `radius_m` round `(lat, lon)` touches.
    fn tile_range(lat: f64, lon: f64, radius_m: f64) -> Result<Vec<(u32, u32)>, HostError> {
        let n = i64::from(1u32 << TILE_ZOOM);
        let dlat = radius_m / DEG_M;
        let c = (lat.abs() + dlat).min(89.9).to_radians().cos().max(1e-6);
        let dlon = dlat / c;
        let at = |la: f64, lo: f64| {
            let (px, py) = lonlat_to_world_px(
                LatLon {
                    lat: la.clamp(-MAX_TILE_LAT, MAX_TILE_LAT),
                    lon: lo,
                },
                TILE_ZOOM,
            );
            ((px / 256.0).floor() as i64, (py / 256.0).floor() as i64)
        };
        let (x0, y1) = at(lat - dlat, lon - dlon);
        let (x1, y0) = at(lat + dlat, lon + dlon);
        let (y0, y1) = (y0.clamp(0, n - 1), y1.clamp(0, n - 1));
        // The world wraps; a disk wider than the world touches every column.
        let (x0, x1) = if dlon >= 180.0 || x1 - x0 + 1 >= n {
            (0, n - 1)
        } else {
            (x0, x1)
        };
        if (x1 - x0 + 1) * (y1 - y0 + 1) > MAX_TILES_PER_QUERY {
            return Err(HostError::TooLarge);
        }
        let mut out = Vec::new();
        for y in y0..=y1 {
            for x in x0..=x1 {
                out.push((x.rem_euclid(n) as u32, y as u32));
            }
        }
        out.dedup();
        Ok(out)
    }

    /// Metres from `(lat, lon)` to the nearest hazard of `class` (0 inside
    /// it), or `cap_m` when none is nearer.
    fn level(&mut self, class: Class, lat: f64, lon: f64, cap_m: f64) -> Result<f64, HostError> {
        self.out_of_time()?;
        if lat.abs() > MAX_TILE_LAT {
            // No tiles there: it is not charted.
            return Ok(if class == Class::Uncovered {
                0.0
            } else {
                cap_m
            });
        }
        let mut best = cap_m;
        if class == Class::Uncovered {
            // The tiles end at the Web Mercator limit: what lies past it is
            // not charted, however far the cap looks.
            best = best.min((MAX_TILE_LAT - lat.abs()) * DEG_M);
        }
        for (x, y) in Self::tile_range(lat, lon, cap_m)? {
            let t = self.tile(x, y)?;
            let mid = tile_mid_lon(x);
            let p = [lon + 360.0 * ((mid - lon) / 360.0).round(), lat];
            let d = match class {
                Class::Land => t.land.dist_m(p, best, f64::INFINITY),
                Class::Base => t.base.dist_m(p, best, f64::INFINITY),
                Class::Shallow => t.shallow.dist_m(p, best, self.min_depth),
                Class::Gap => t.gap.dist_m(p, best, f64::INFINITY),
                Class::Uncovered => t.uncovered.dist_m(p, best, f64::INFINITY),
            };
            best = best.min(d);
            if best <= 0.0 {
                break;
            }
        }
        Ok(best)
    }

    fn reach(&self, class: Class) -> f64 {
        REACH_SLACK_M
            + match class {
                Class::Base => self.berth,
                _ => self.cl,
            }
    }

    /// `level` for the class with its own cap.
    fn level_of(&mut self, class: Class, lat: f64, lon: f64) -> Result<f64, HostError> {
        let cap = self.reach(class) + CAP_EXTRA_M;
        self.level(class, lat, lon, cap)
    }

    /// Bisects between the point that was clear and the first sample that
    /// was not, to a millimetre.
    fn refine(
        &mut self,
        class: Class,
        arc: &Arc,
        clear_at: Option<f64>,
        hit_at: f64,
    ) -> Result<(f64, (f64, f64)), HostError> {
        let reach = self.reach(class);
        let (mut lo, mut hi) = (clear_at.unwrap_or(hit_at), hit_at);
        while hi - lo > 1e-3 {
            let mid = (lo + hi) / 2.0;
            let (lat, lon) = arc.at(mid);
            if self.level_of(class, lat, lon)? <= reach {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        Ok((hi, arc.at(hi)))
    }

    /// One segment (see the module notes). The path is the shorter
    /// great-circle arc. For each class of trouble the distance from a point
    /// to the nearest bit of it changes by at most the distance moved, so
    /// from a point at distance `d` with a reach `r` the path cannot touch
    /// the reach before it has gone `d - r` metres; the step is half of that,
    /// at least 1 m. A feature anywhere near the path is never jumped over,
    /// whatever its size.
    fn check_one(&mut self, s: &ChartSegment, index: usize) -> Result<SegmentResult, HostError> {
        let arc = Arc::new(
            (s.from.lat_deg, s.from.lon_deg),
            (s.to.lat_deg, s.to.lon_deg),
        )
        .map_err(|_| {
            HostError::InvalidInput(format!(
                "segment {index}: the ends are exactly opposite, so there is no shorter arc"
            ))
        })?;
        let len = arc.len_m();
        const ALL: [Class; 5] = [
            Class::Land,
            Class::Base,
            Class::Shallow,
            Class::Gap,
            Class::Uncovered,
        ];
        // For each class: where the walk first met it (clear_at, hit_at).
        let mut found: [Option<(Option<f64>, f64)>; 5] = [None; 5];
        let idx = |c: Class| ALL.iter().position(|x| *x == c).unwrap_or(0);
        let (mut d, mut prev) = (0.0_f64, None::<f64>);
        loop {
            let (lat, lon) = arc.at(d);
            let mut step = f64::INFINITY;
            for class in ALL {
                let k = idx(class);
                if found[k].is_some() {
                    continue;
                }
                // Once shallow water is met, `unknown` cannot be the worst.
                if matches!(class, Class::Gap | Class::Uncovered)
                    && found[idx(Class::Shallow)].is_some()
                {
                    continue;
                }
                let level = self.level_of(class, lat, lon)?;
                let reach = self.reach(class);
                if level <= reach {
                    found[k] = Some((prev, d));
                } else {
                    step = step.min(((level - reach) * 0.5).max(MIN_STEP_M));
                }
            }
            // Land ends the walk: it is the worst class. (Land and base land
            // are looked at until one is met, so `step` is a number here.)
            if found[idx(Class::Land)].is_some() || found[idx(Class::Base)].is_some() || d >= len {
                break;
            }
            prev = Some(d);
            d = (d + step).min(len);
        }
        let result = |class, hit: Option<(f64, f64)>, base_only| SegmentResult {
            class,
            first_fail: hit.map(|(lat, lon)| PLatLon {
                lat_deg: lat,
                lon_deg: lon,
            }),
            base_map_only: base_only,
        };
        // Worst class first. For land there are two sources; the earlier
        // along the path decides, and a vector chart wins a tie.
        let vec_land = match found[idx(Class::Land)] {
            Some((c, h)) => Some(self.refine(Class::Land, &arc, c, h)?),
            None => None,
        };
        let base_land = match found[idx(Class::Base)] {
            Some((c, h)) => Some(self.refine(Class::Base, &arc, c, h)?),
            None => None,
        };
        match (vec_land, base_land) {
            (Some(v), Some(b)) if b.0 < v.0 => {
                return Ok(result(SegmentClass::Land, Some(b.1), true));
            }
            (Some(v), _) => return Ok(result(SegmentClass::Land, Some(v.1), false)),
            (None, Some(b)) => return Ok(result(SegmentClass::Land, Some(b.1), true)),
            (None, None) => {}
        }
        if let Some((c, h)) = found[idx(Class::Shallow)] {
            let (_, p) = self.refine(Class::Shallow, &arc, c, h)?;
            return Ok(result(SegmentClass::Shallow, Some(p), false));
        }
        let gap = match found[idx(Class::Gap)] {
            Some((c, h)) => Some(self.refine(Class::Gap, &arc, c, h)?),
            None => None,
        };
        let unc = match found[idx(Class::Uncovered)] {
            Some((c, h)) => Some(self.refine(Class::Uncovered, &arc, c, h)?),
            None => None,
        };
        match (gap, unc) {
            // A place inside a vector chart wins a tie: only the uncovered
            // are covered "by the base map only".
            (Some(g), Some(u)) if u.0 < g.0 => Ok(result(SegmentClass::Unknown, Some(u.1), true)),
            (Some(g), _) => Ok(result(SegmentClass::Unknown, Some(g.1), false)),
            (None, Some(u)) => Ok(result(SegmentClass::Unknown, Some(u.1), true)),
            (None, None) => Ok(result(SegmentClass::Clear, None, false)),
        }
    }

    /// One mask cell (see the WIT `mask-cell`). The cell is judged by the
    /// distance from its centre to each class of hazard, the cell taken as
    /// the disk round the centre that holds all of it, so the mask is never
    /// more optimistic than `check-segments`.
    fn classify_cell(
        &mut self,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
    ) -> Result<u8, HostError> {
        let (clat, clon) = ((south + north) / 2.0, geom_norm_lon((west + east) / 2.0));
        if south.abs() > MAX_TILE_LAT || north.abs() > MAX_TILE_LAT {
            return Ok(CHECK);
        }
        let r = cell_radius_m(south, west, north, east);
        let (cl, berth) = (self.cl + REACH_SLACK_M, self.berth + REACH_SLACK_M);

        // Land: the whole cell lies in it, or within the clearance of it.
        let cap = cl + r + CAP_EXTRA_M;
        let d_land = self.level(Class::Land, clat, clon, cap)?;
        if d_land + r <= self.cl {
            return Ok(LAND);
        }
        if d_land == 0.0 && self.wholly_in(Class::Land, clat, clon, r)? {
            return Ok(LAND);
        }
        if d_land - r <= cl {
            return Ok(CHECK);
        }
        let d_shallow = self.level(Class::Shallow, clat, clon, cl + r + CAP_EXTRA_M)?;
        if d_shallow - r <= cl {
            return Ok(CHECK);
        }
        let d_base = self.level(Class::Base, clat, clon, berth + r + CAP_EXTRA_M)?;
        if d_base - r <= berth {
            return Ok(CHECK);
        }
        let d_gap = self.level(Class::Gap, clat, clon, cl + r + CAP_EXTRA_M)?;
        let d_unc = self.level(Class::Uncovered, clat, clon, cl + r + CAP_EXTRA_M)?;
        if d_gap - r > cl && d_unc - r > cl {
            return Ok(OPEN);
        }
        if self.wholly_unknown(clat, clon, r)? {
            return Ok(OPEN_UNCHARTED);
        }
        Ok(CHECK)
    }

    /// The disk of `r` metres round the point is inside one tile and the
    /// point is inside `class` with no edge of it within `r`.
    fn wholly_in(&mut self, class: Class, lat: f64, lon: f64, r: f64) -> Result<bool, HostError> {
        let tiles = Self::tile_range(lat, lon, r)?;
        let [(x, y)] = tiles[..] else {
            return Ok(false);
        };
        let t = self.tile(x, y)?;
        let mid = tile_mid_lon(x);
        let p = [lon + 360.0 * ((mid - lon) / 360.0).round(), lat];
        let region = match class {
            Class::Land => &t.land,
            Class::Base => &t.base,
            Class::Shallow => &t.shallow,
            Class::Gap => &t.gap,
            Class::Uncovered => &t.uncovered,
        };
        Ok(region.contains(p, f64::INFINITY) && region.edge_dist_m(p, r + 1.0, f64::INFINITY) > r)
    }

    /// Every place of the disk of `r` metres round the point is uncharted
    /// (no vector chart covers it, or the chart gives no depth there).
    fn wholly_unknown(&mut self, lat: f64, lon: f64, r: f64) -> Result<bool, HostError> {
        let tiles = Self::tile_range(lat, lon, r)?;
        let mut all = true;
        for (x, y) in &tiles {
            if !self.tile(*x, *y)?.all_uncovered {
                all = false;
                break;
            }
        }
        if all {
            return Ok(true);
        }
        Ok(self.wholly_in(Class::Uncovered, lat, lon, r)?
            || self.wholly_in(Class::Gap, lat, lon, r)?)
    }
}

/// The disk round a mask cell's centre that holds every arc between two
/// points of the cell, metres, with the reach slack.
fn cell_radius_m(south: f64, west: f64, north: f64, east: f64) -> f64 {
    let low = south.abs().min(north.abs());
    let high = south.abs().max(north.abs());
    let width_m = (east - west) * low.to_radians().cos() * DEG_M;
    let height_m = (north - south) * DEG_M;
    let half_diag = 0.5 * width_m.hypot(height_m);
    // A great-circle arc between two points of the cell can leave the
    // cell's box poleward: by at most its sagitta.
    let chord = width_m.hypot(height_m);
    let bulge = chord * chord / (8.0 * EARTH_RADIUS_M) * high.min(89.0).to_radians().tan();
    half_diag + bulge + REACH_SLACK_M
}

/// A longitude in -180 to 180.
fn geom_norm_lon(lon: f64) -> f64 {
    let v = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if v >= 180.0 { -180.0 } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The radius of a mask cell holds the poleward bulge of a great-circle
    /// arc across it. (No leg was found that escapes the plain half
    /// diagonal, because that is taken at the cell's widest edge, so this
    /// pins the term itself, not a leg.)
    #[test]
    fn cell_radius_holds_the_bulge() {
        // 4 degrees wide and half a degree tall at 80 N: a chord of 84 km,
        // about 1 km poleward.
        let (s, w, n, e) = (80.0, 0.0, 80.5, 4.0);
        let height_m = (n - s) * DEG_M;
        let width_m = (e - w) * 80.0_f64.to_radians().cos() * DEG_M;
        let half_diag = 0.5 * width_m.hypot(height_m);
        let r = cell_radius_m(s, w, n, e);
        assert!(r - half_diag - REACH_SLACK_M > 900.0, "{r} {half_diag}");
        assert!(r - half_diag - REACH_SLACK_M < 1200.0, "{r} {half_diag}");
    }
}
