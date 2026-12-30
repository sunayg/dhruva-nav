// SPDX-License-Identifier: GPL-3.0-or-later
//! All stations of all sources: duplicates removed, a grid index, a bounded
//! cache of constants, and predictions by station id.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{Duration, NaiveDate, Offset, TimeZone};
use chrono_tz::Tz;
use dhruva_core::geo::distance_nm;
use dhruva_core::{Bounds, LatLon};
use lru::LruCache;

use crate::error::TideError;
use crate::events::{Event, EventKind};
use crate::file::{DataFile, open_data_file};
use crate::predict::Curve;
use crate::station::{Constants, StationDetail, StationKind, StationRecord};
use crate::subordinate::build_curve;
use crate::zone::resolve_zone;

/// Constants kept in memory.
const CACHE_ENTRIES: usize = 256;
/// Two stations closer than this with the same name are the same station.
const DUPLICATE_NM: f64 = 0.01;
/// Window for the state of a station: events this far each side of now.
const STATE_WINDOW_S: i64 = 13 * 3600;
/// Longest window of `predict`.
const MAX_WINDOW_S: i64 = 8 * 86400;
/// Spacing of the points of `predict`.
const POINT_STEP_S: i64 = 600;
/// How far ahead `now` looks for the next turn.
const NEXT_LOOKAHEAD_S: i64 = 26 * 3600;
/// `now` refuses times further than this from 1970 (about 35 000 years),
/// so that no window or offset added to a time can overflow.
const MAX_NOW_ABS_S: u64 = 1 << 40;
/// A current weaker than this is slack, knots.
const SLACK_KN: f64 = 0.1;
const M_PER_FT: f64 = 0.3048;

#[derive(Debug, Clone)]
pub struct SourceSpec {
    /// Source key (ruling 5): `builtin:xtide`, `builtin:ticon` or a path.
    pub key: String,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct SourceStatus {
    pub key: String,
    pub name: String,
    /// Listed stations read from the file (before duplicates are dropped).
    pub stations: usize,
    pub error: Option<String>,
    /// Problems with single lines or records that were skipped.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StationId(pub String);

#[derive(Debug, Clone, PartialEq)]
pub struct StationInfo {
    pub id: StationId,
    pub name: String,
    pub kind: StationKind,
    pub is_reference: bool,
    pub pos: LatLon,
    pub zone: String,
    pub zone_known: bool,
    pub source_name: String,
    pub data_source: String,
    pub reference_name: Option<String>,
    pub flood_dir_deg: Option<f64>,
    pub ebb_dir_deg: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StationState {
    pub info: StationInfo,
    /// Metres or knots.
    pub value: f64,
    pub rising: bool,
    /// Tides: 0 at the last low to 1 at the high, from events within ±13 h;
    /// 0.5 if there are none.
    pub level_fraction: f64,
    /// Currents: the flood direction if the value is not negative, else the
    /// ebb direction.
    pub direction_deg: Option<f64>,
    pub slack: bool,
    /// Why there is no prediction (value and level are NaN then).
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prediction {
    pub info: StationInfo,
    /// Every 600 s from `from` to `to` inclusive: (unix s, metres or knots).
    pub points: Vec<(i64, f64)>,
    pub events: Vec<Event>,
    /// Offset of the station's zone from UTC at `from`.
    pub utc_offset_s: i32,
    pub event_offsets_s: Vec<i32>,
}

/// A station at one moment, for its sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct TideNow {
    pub info: StationInfo,
    pub at_s: i64,
    /// Height in metres for a tide, speed in knots (+ flood) for a current.
    pub value: f64,
    pub rising: bool,
    /// Currents: the flood or ebb direction, as in `StationState`.
    pub direction_deg: Option<f64>,
    pub slack: bool,
    /// The first high or low water (tide) or slack (current) after `at_s`,
    /// within 26 h.
    pub next: Option<Event>,
    /// Offset of the station's zone from UTC at `next`; 0 if there is none.
    pub next_offset_s: i32,
}

struct Source {
    key: String,
    name: String,
    file: Option<DataFile>,
}

/// A visible station.
struct Entry {
    source: usize,
    /// Index in the file's station list.
    index: usize,
    /// Depth in metres from a name like "(depth 21 ft)"; 0 if none.
    depth_m: f64,
}

pub struct TideLibrary {
    sources: Vec<Source>,
    entries: Vec<Entry>,
    by_id: HashMap<String, usize>,
    /// 1° × 1° cells (floor lat, floor lon) → entry numbers.
    grid: HashMap<(i32, i32), Vec<u32>>,
    cache: Mutex<LruCache<(usize, usize), Arc<Constants>>>,
}

fn cell(lat: f64, lon: f64) -> (i32, i32) {
    (lat.floor() as i32, lon.floor() as i32)
}

/// The box with latitudes inside ±90 and longitudes inside ±180 (a box
/// that wraps, such as east 190, becomes west > east; one 360° wide or more
/// is the whole circle). `None` for a NaN or infinite edge or south > north.
fn normalise(b: Bounds) -> Option<Bounds> {
    if ![b.south, b.west, b.north, b.east]
        .iter()
        .all(|x| x.is_finite())
    {
        return None;
    }
    let (south, north) = (b.south.max(-90.0), b.north.min(90.0));
    if south > north {
        return None;
    }
    if b.east - b.west >= 360.0 {
        return Some(Bounds {
            south,
            west: -180.0,
            north,
            east: 180.0,
        });
    }
    let wrap = |x: f64| {
        if (-180.0..=180.0).contains(&x) {
            x
        } else {
            (x + 180.0).rem_euclid(360.0) - 180.0
        }
    };
    Some(Bounds {
        south,
        west: wrap(b.west),
        north,
        east: wrap(b.east),
    })
}

/// Depth in metres from "(depth N ft)" or "(depth N m)"; 0 if the name has
/// none, so a station without a depth counts as the shallowest.
fn depth_m(name: &str) -> f64 {
    let Some(i) = name.find("(depth ") else {
        return 0.0;
    };
    let rest = &name[i + "(depth ".len()..];
    let Some(end) = rest.find(')') else {
        return 0.0;
    };
    let mut parts = rest[..end].split_whitespace();
    let (Some(n), Some(unit)) = (parts.next(), parts.next()) else {
        return 0.0;
    };
    let Ok(n) = n.parse::<f64>() else {
        return 0.0;
    };
    match unit {
        "ft" => n * M_PER_FT,
        "m" => n,
        _ => 0.0,
    }
}

impl TideLibrary {
    /// Open every source, in priority order. A source that fails is listed
    /// with its error and the rest load.
    pub fn load(specs: &[SourceSpec]) -> (TideLibrary, Vec<SourceStatus>) {
        let mut lib = TideLibrary {
            sources: Vec::new(),
            entries: Vec::new(),
            by_id: HashMap::new(),
            grid: HashMap::new(),
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(CACHE_ENTRIES).unwrap_or(NonZeroUsize::MIN),
            )),
        };
        let mut statuses = Vec::new();
        // Visible stations of the sources so far, by name.
        let mut seen: HashMap<String, Vec<LatLon>> = HashMap::new();
        for spec in specs {
            let mut status = SourceStatus {
                key: spec.key.clone(),
                name: spec.name.clone(),
                stations: 0,
                error: None,
                warnings: Vec::new(),
            };
            let source = lib.sources.len();
            let file = if lib.sources.iter().any(|o| o.key == spec.key) {
                status.error = Some(format!(
                    "{}: the source key {} is used twice",
                    spec.path.display(),
                    spec.key
                ));
                None
            } else {
                match open_data_file(&spec.path) {
                    Ok((file, warnings)) => {
                        status.warnings = warnings.iter().map(|w| w.to_string()).collect();
                        Some(file)
                    }
                    Err(e) => {
                        status.error = Some(e.to_string());
                        None
                    }
                }
            };
            if let Some(file) = &file {
                let mut this_source: Vec<(&str, LatLon)> = Vec::new();
                for (index, rec) in file.stations().iter().enumerate() {
                    if !rec.listed {
                        continue;
                    }
                    status.stations += 1;
                    let dup = seen
                        .get(&rec.name)
                        .is_some_and(|v| v.iter().any(|&p| distance_nm(p, rec.pos) < DUPLICATE_NM));
                    if dup {
                        continue;
                    }
                    this_source.push((&rec.name, rec.pos));
                    let n = lib.entries.len();
                    lib.entries.push(Entry {
                        source,
                        index,
                        depth_m: depth_m(&rec.name),
                    });
                    lib.by_id.insert(format!("{}#{}", spec.key, rec.record), n);
                    lib.grid
                        .entry(cell(rec.pos.lat, rec.pos.lon))
                        .or_default()
                        .push(n as u32);
                }
                for (name, pos) in this_source {
                    seen.entry(name.to_string()).or_default().push(pos);
                }
            }
            lib.sources.push(Source {
                key: spec.key.clone(),
                name: spec.name.clone(),
                file,
            });
            statuses.push(status);
        }
        (lib, statuses)
    }

    fn record(&self, e: &Entry) -> (&DataFile, &StationRecord) {
        // Entries are made only from stations of an open file.
        let file = self.sources[e.source].file.as_ref().expect("open source");
        (file, &file.stations()[e.index])
    }

    fn info_of(&self, e: &Entry) -> StationInfo {
        let (file, rec) = self.record(e);
        let src = &self.sources[e.source];
        let reference_name = match &rec.detail {
            StationDetail::Subordinate(o) => {
                file.stations().get(o.reference).map(|r| r.name.clone())
            }
            StationDetail::Reference { .. } => None,
        };
        StationInfo {
            id: StationId(format!("{}#{}", src.key, rec.record)),
            name: rec.name.clone(),
            kind: rec.kind,
            is_reference: matches!(rec.detail, StationDetail::Reference { .. }),
            pos: rec.pos,
            zone: rec.zone.clone(),
            zone_known: resolve_zone(&rec.zone).is_some(),
            source_name: src.name.clone(),
            data_source: rec.data_source.clone(),
            reference_name,
            flood_dir_deg: rec.flood_dir_deg,
            ebb_dir_deg: rec.ebb_dir_deg,
        }
    }

    fn entry(&self, id: &StationId) -> Option<&Entry> {
        self.by_id.get(&id.0).map(|&n| &self.entries[n])
    }

    /// A fresh curve; a subordinate's curve has state, so it is never shared.
    fn curve(&self, e: &Entry) -> Result<Box<dyn Curve + Send>, TideError> {
        let file = self.sources[e.source].file.as_ref().expect("open source");
        let constants = |record: usize| -> Result<Arc<Constants>, TideError> {
            let key = (e.source, record);
            if let Some(c) = self.lock_cache().get(&key) {
                return Ok(Arc::clone(c));
            }
            let c = Arc::new(file.constants(record)?);
            self.lock_cache().put(key, Arc::clone(&c));
            Ok(c)
        };
        build_curve(file.tables(), file.stations(), e.index, &constants)
    }

    fn lock_cache(&self) -> std::sync::MutexGuard<'_, LruCache<(usize, usize), Arc<Constants>>> {
        // A panic while holding the lock leaves a usable cache.
        self.cache.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Constants held in the cache (for tests).
    pub fn cached_constants(&self) -> usize {
        self.lock_cache().len()
    }

    pub fn station(&self, id: &StationId) -> Option<StationInfo> {
        self.entry(id).map(|e| self.info_of(e))
    }

    /// Entry numbers inside `bounds`, in listing order (references first,
    /// then subordinates; source priority, then record order), with current
    /// stations at the same place ordered shallowest first.
    fn ordered_in(&self, bounds: Bounds) -> Vec<usize> {
        let Some(bounds) = normalise(bounds) else {
            return Vec::new();
        };
        let (lat0, lat1) = (bounds.south.floor() as i32, bounds.north.floor() as i32);
        let lon_ranges: Vec<(i32, i32)> = if bounds.west <= bounds.east {
            vec![(bounds.west.floor() as i32, bounds.east.floor() as i32)]
        } else {
            vec![
                (bounds.west.floor() as i32, 180),
                (-180, bounds.east.floor() as i32),
            ]
        };
        let mut found: Vec<usize> = Vec::new();
        for lat in lat0..=lat1 {
            for &(a, b) in &lon_ranges {
                for lon in a..=b {
                    let Some(v) = self.grid.get(&(lat, lon)) else {
                        continue;
                    };
                    for &n in v {
                        let n = n as usize;
                        if bounds.contains(self.record(&self.entries[n]).1.pos) {
                            found.push(n);
                        }
                    }
                }
            }
        }
        let is_sub = |n: usize| {
            !matches!(
                self.record(&self.entries[n]).1.detail,
                StationDetail::Reference { .. }
            )
        };
        found.sort_by_key(|&n| (is_sub(n), n));
        self.shallowest_first(found, is_sub)
    }

    /// Group current stations at one place (within 0.01 nm) at the slot of
    /// the first of them, shallowest first (ruling 15).
    fn shallowest_first(&self, found: Vec<usize>, is_sub: impl Fn(usize) -> bool) -> Vec<usize> {
        let info = |n: usize| {
            let r = self.record(&self.entries[n]).1;
            (r.kind == StationKind::Current, r.pos)
        };
        let mut out = Vec::with_capacity(found.len());
        let mut taken = vec![false; found.len()];
        for i in 0..found.len() {
            if taken[i] {
                continue;
            }
            let (current, pos) = info(found[i]);
            let mut group = vec![found[i]];
            if current {
                for j in i + 1..found.len() {
                    if taken[j] || is_sub(found[j]) != is_sub(found[i]) {
                        continue;
                    }
                    let (c2, p2) = info(found[j]);
                    // Cheap test first: 0.01 nm is under 0.0002 degrees.
                    if c2 && (p2.lat - pos.lat).abs() < 0.001 && distance_nm(pos, p2) < DUPLICATE_NM
                    {
                        taken[j] = true;
                        group.push(found[j]);
                    }
                }
                group.sort_by(|&a, &b| {
                    self.entries[a]
                        .depth_m
                        .partial_cmp(&self.entries[b].depth_m)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            out.extend(group);
        }
        out
    }

    /// Stations inside `bounds`, in the order of `stations_in`, without
    /// their state (no prediction is made).
    pub fn list_in(&self, bounds: Bounds, max: usize) -> Vec<StationInfo> {
        self.ordered_in(bounds)
            .into_iter()
            .take(max)
            .map(|n| self.info_of(&self.entries[n]))
            .collect()
    }

    /// Stations inside `bounds` with their state at `at_s`: at most `max`,
    /// references first. A station that cannot be predicted at that time
    /// (for example outside the years of its tables) comes back with a NaN
    /// value and `error` set.
    pub fn stations_in(&self, bounds: Bounds, at_s: i64, max: usize) -> Vec<StationState> {
        let mut out = Vec::new();
        for n in self.ordered_in(bounds) {
            if out.len() >= max {
                break;
            }
            out.push(self.state_of(&self.entries[n], at_s));
        }
        out
    }

    fn state_of(&self, e: &Entry, at_s: i64) -> StationState {
        let info = self.info_of(e);
        match self.try_state_of(e, info.clone(), at_s) {
            Ok(s) => s,
            Err(err) => StationState {
                info,
                value: f64::NAN,
                rising: false,
                level_fraction: f64::NAN,
                direction_deg: None,
                slack: false,
                error: Some(err.to_string()),
            },
        }
    }

    fn try_state_of(
        &self,
        e: &Entry,
        info: StationInfo,
        at_s: i64,
    ) -> Result<StationState, TideError> {
        let mut curve = self.curve(e)?;
        let value = curve.value(at_s)?;
        let rising = curve.slope(at_s)? > 0.0;
        let events = curve.events(at_s - STATE_WINDOW_S, at_s + STATE_WINDOW_S)?;
        match info.kind {
            StationKind::Tide => {
                let prev = events.iter().rfind(|ev| {
                    ev.t_s <= at_s && matches!(ev.kind, EventKind::High | EventKind::Low)
                });
                let next = events.iter().find(|ev| {
                    ev.t_s > at_s && matches!(ev.kind, EventKind::High | EventKind::Low)
                });
                let level_fraction = match (prev, next) {
                    (Some(p), Some(n)) => {
                        let (lo, hi) = (p.value.min(n.value), p.value.max(n.value));
                        if hi - lo > 1e-9 {
                            ((value - lo) / (hi - lo)).clamp(0.0, 1.0)
                        } else {
                            0.5
                        }
                    }
                    _ => 0.5,
                };
                Ok(StationState {
                    info,
                    value,
                    rising,
                    level_fraction,
                    direction_deg: None,
                    slack: false,
                    error: None,
                })
            }
            StationKind::Current => {
                let direction_deg = if value >= 0.0 {
                    info.flood_dir_deg
                } else {
                    info.ebb_dir_deg
                };
                Ok(StationState {
                    info,
                    value,
                    rising,
                    level_fraction: 0.5,
                    direction_deg,
                    slack: value.abs() < SLACK_KN,
                    error: None,
                })
            }
        }
    }

    fn zone_of(&self, e: &Entry) -> Tz {
        resolve_zone(&self.record(e).1.zone).unwrap_or(Tz::UTC)
    }

    /// The state of one station at `at_s`, worked out as in `stations_in`,
    /// and its next turn. A station that cannot be predicted then is an
    /// error. The next turn is `None` if there is none to be found.
    pub fn now(&self, id: &StationId, at_s: i64) -> Result<TideNow, TideError> {
        let e = self
            .entry(id)
            .ok_or_else(|| TideError::NotFound(id.0.clone()))?;
        if at_s.unsigned_abs() > MAX_NOW_ABS_S {
            return Err(TideError::InvalidInput("the time is out of range".into()));
        }
        let state = self.try_state_of(e, self.info_of(e), at_s)?;
        let kind = state.info.kind;
        let mut curve = self.curve(e)?;
        // The look-ahead can leave the years of the tables while the value
        // is fine: then look only as far as the state itself did.
        let next = curve
            .events(at_s, at_s + NEXT_LOOKAHEAD_S)
            .or_else(|_| curve.events(at_s, at_s + STATE_WINDOW_S))
            .unwrap_or_default()
            .into_iter()
            .find(|ev| {
                ev.t_s > at_s
                    && match kind {
                        StationKind::Tide => matches!(ev.kind, EventKind::High | EventKind::Low),
                        StationKind::Current => ev.kind == EventKind::Slack,
                    }
            });
        let tz = self.zone_of(e);
        Ok(TideNow {
            next_offset_s: next.map_or(0, |ev| offset_s(tz, ev.t_s)),
            info: state.info,
            at_s,
            value: state.value,
            rising: state.rising,
            direction_deg: state.direction_deg,
            slack: state.slack,
            next,
        })
    }

    /// The curve of a station from `from_s` to `to_s` (at most 8 days).
    pub fn predict(&self, id: &StationId, from_s: i64, to_s: i64) -> Result<Prediction, TideError> {
        let Some(span) = to_s.checked_sub(from_s) else {
            return Err(TideError::InvalidInput("the window is too long".into()));
        };
        if span <= 0 {
            return Err(TideError::InvalidInput(
                "the end is not after the start".into(),
            ));
        }
        if span > MAX_WINDOW_S {
            return Err(TideError::InvalidInput(
                "the window is longer than 8 days".into(),
            ));
        }
        let e = self
            .entry(id)
            .ok_or_else(|| TideError::NotFound(id.0.clone()))?;
        let mut curve = self.curve(e)?;
        let mut points = Vec::with_capacity((span / POINT_STEP_S + 1) as usize);
        let mut t = from_s;
        while t <= to_s {
            points.push((t, curve.value(t)?));
            match t.checked_add(POINT_STEP_S) {
                Some(n) => t = n,
                None => break,
            }
        }
        let events = curve.events(from_s, to_s)?;
        let tz = self.zone_of(e);
        let offset_at = |t_s: i64| offset_s(tz, t_s);
        Ok(Prediction {
            info: self.info_of(e),
            utc_offset_s: offset_at(from_s),
            event_offsets_s: events.iter().map(|ev| offset_at(ev.t_s)).collect(),
            points,
            events,
        })
    }

    /// Unix seconds of the start of a day in the station's zone and of the
    /// next day: the real local midnights, so a day can be 23 or 25 h.
    pub fn station_day(
        &self,
        id: &StationId,
        y: i32,
        m: u32,
        d: u32,
    ) -> Result<(i64, i64), TideError> {
        let e = self
            .entry(id)
            .ok_or_else(|| TideError::NotFound(id.0.clone()))?;
        let tz = self.zone_of(e);
        let day = NaiveDate::from_ymd_opt(y, m, d)
            .ok_or_else(|| TideError::InvalidInput(format!("no such day: {y}-{m}-{d}")))?;
        let next = day
            .succ_opt()
            .ok_or_else(|| TideError::InvalidInput(format!("no day after {y}-{m}-{d}")))?;
        Ok((midnight(tz, day)?, midnight(tz, next)?))
    }
}

/// Offset of `tz` from UTC at `t_s`, seconds; 0 for a time chrono cannot hold.
fn offset_s(tz: Tz, t_s: i64) -> i32 {
    chrono::DateTime::from_timestamp(t_s, 0)
        .map(|d| d.with_timezone(&tz).offset().fix().local_minus_utc())
        .unwrap_or(0)
}

/// Start of `day` in `tz`. In a DST overlap the earliest instant; in a gap
/// (no midnight that day) the first instant that exists.
fn midnight(tz: Tz, day: NaiveDate) -> Result<i64, TideError> {
    let start = day.and_hms_opt(0, 0, 0).unwrap_or_default();
    if let Some(t) = tz.from_local_datetime(&start).earliest() {
        return Ok(t.timestamp());
    }
    for minutes in 1..=24 * 60 {
        let local = start + Duration::minutes(minutes);
        if let Some(t) = tz.from_local_datetime(&local).earliest() {
            return Ok(t.timestamp());
        }
    }
    Err(TideError::InvalidInput(format!("no midnight on {day}")))
}
