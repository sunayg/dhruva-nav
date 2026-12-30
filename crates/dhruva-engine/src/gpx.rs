// SPDX-License-Identifier: GPL-3.0-or-later
//! GPX import and export for the engine (design §2.5).
//!
//! # Import
//! * The file is read with `dhruva_gpx::read_file` only (never a buffer of
//!   the whole file), so one XML event cannot copy the input.
//! * The import writes on a connection of its own, and holds neither `core`
//!   nor `aux` while it parses or writes. The engine takes `core` only to
//!   send `DataChanged` at the end.
//! * Rows go in short transactions (at most `DELETE_CHUNK` rows, and a
//!   transaction open for `MAX_TX_OPEN` is committed; the reveal and delete
//!   batches are sized by the time they take, see `Batcher`), each
//!   followed by a pause of `DELETE_YIELD`. The pause is pacing, not a wait
//!   for a job: SQLite's busy handler is not a fair queue, so an import that
//!   took the write lock again at once could starve a MOB or anchor save
//!   waiting on `core`.
//! * Every row is tagged with the import's id and hidden from lists until
//!   the last transaction clears the tag on the parent rows.
//! * An import tags only rows it creates new, with a plain `INSERT`, never
//!   an upsert. A known id is skipped or given a new id (design §2.5), so a
//!   crash can never leave the user's own row tagged for the cleanup.
//! * The import's connection runs with `synchronous = NORMAL`: a commit
//!   writes the WAL but does not wait for the disk, so the write lock is
//!   not held through an fsync (on slow storage one took 300 ms, issue
//!   #40). After each commit the import syncs the WAL file itself, with
//!   the lock free, so a FULL commit on the engine's connection (an anchor,
//!   MOB or track-point save, under `core`) does not have to flush the
//!   import's pages. SQLite still syncs the WAL header under the lock when
//!   the WAL starts over after a checkpoint (about once per 4 MB). The
//!   checkpoints themselves never run in a commit: the checkpoint thread
//!   runs them on a connection of its own (`crate::checkpoint`, #43). WAL mode
//!   stays safe from corruption with NORMAL; a power cut between a commit
//!   and its sync can lose that commit, which leaves hidden rows the next
//!   start deletes, or part of a big import's reveal (as a crash part way
//!   does). Every other connection keeps FULL, and a FULL commit syncs the
//!   whole WAL, so a save after the import is as durable as before.
//! * Whole-file errors are `BadFile`, naming the file. Any error after rows
//!   were written deletes this import's rows at once.

use crate::data_slot::Aux;
use crate::error::EngineError;
use crate::store::{
    BATCH_START, Batcher, DELETE_CHUNK, DELETE_YIELD, Store, format_time, parse_time,
};
use chrono::{DateTime, Utc};
use dhruva_core::{Bounds, LatLon, distance_nm};
pub use dhruva_gpx::TRACK_POINT_LIMIT;
use dhruva_gpx::{
    GpxFileError, GpxPoint, GpxRoute, GpxSink, GpxTrackHead, GpxWriter, Limits, Problem, SinkStop,
    id_for, read_file,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use uuid::Uuid;

type Result<T> = std::result::Result<T, EngineError>;

/// One item of a file, as the preview shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewItem {
    /// The item's index in the file, per kind. Pass it in `GpxSelection`.
    pub index: usize,
    pub name: String,
    pub points: usize,
    /// Why the item will not be imported (greyed in the preview): "already in
    /// Dhruva", "no valid points" or "fewer than 2 points".
    pub skip_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GpxPreview {
    pub file_name: String,
    pub waypoints: Vec<PreviewItem>,
    pub routes: Vec<PreviewItem>,
    pub tracks: Vec<PreviewItem>,
    pub problems: Vec<String>,
    pub truncated: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GpxSelection {
    pub waypoints: Vec<usize>,
    pub routes: Vec<usize>,
    pub tracks: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GpxImportReport {
    pub waypoints: usize,
    pub routes: usize,
    pub tracks: usize,
    /// Lines saying what was skipped or changed (items, dropped points,
    /// cut text). Capped; the last line may say how many are not listed.
    pub skipped: Vec<String>,
    /// How many items or points were really left out (not the notes about
    /// text that was cut or a time that was dropped from a kept point).
    pub skipped_count: usize,
    pub bounds: Option<Bounds>,
    /// Set when the file ended early; the complete items were imported.
    pub truncated: Option<String>,
}

/// What to export. `None` means all of that kind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExportSelection {
    pub waypoints: Option<Vec<Uuid>>,
    pub routes: Option<Vec<Uuid>>,
    pub tracks: Option<Vec<Uuid>>,
}

/// Test hooks of an import.
pub(crate) struct ImportHooks {
    pub fail_after: AtomicUsize,
    pub crash: AtomicBool,
    /// Rows the running (or last) import has written.
    pub rows: AtomicUsize,
    /// Items and points the reader has handed to the import so far.
    pub calls: AtomicUsize,
    /// Times the running (or last) import synced the WAL after a commit.
    pub wal_syncs: AtomicUsize,
    /// Once this many rows are written, `pause` runs once, inside the open
    /// write transaction (the import holds the file's write lock).
    pub pause_at: AtomicUsize,
    pub pause: std::sync::Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>>,
}

impl Default for ImportHooks {
    fn default() -> Self {
        ImportHooks {
            fail_after: AtomicUsize::new(usize::MAX),
            crash: AtomicBool::new(false),
            rows: AtomicUsize::new(0),
            calls: AtomicUsize::new(0),
            wal_syncs: AtomicUsize::new(0),
            pause_at: AtomicUsize::new(usize::MAX),
            pause: std::sync::Mutex::new(None),
        }
    }
}

/// The file's name, for messages.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn file_error(name: &str, e: impl std::fmt::Display) -> EngineError {
    EngineError::BadFile(format!("{name}: {e}"))
}

fn from_gpx(name: &str, e: GpxFileError) -> EngineError {
    file_error(name, e)
}

/// Same place, to 1e-6 degrees (§2.5 "Duplicates").
fn same_pos(a: LatLon, b: LatLon) -> bool {
    (a.lat - b.lat).abs() <= 1e-6 && (a.lon - b.lon).abs() <= 1e-6
}

/// The name, or "Mark 3" (item 3 of its kind) when it is empty.
fn display_name(name: Option<&str>, what: &str, index: usize) -> String {
    match name.map(str::trim) {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => format!("{what} {}", index + 1),
    }
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

const ALREADY: &str = "already in Dhruva";

/// Longest item name the preview keeps.
const PREVIEW_NAME_CHARS: usize = 200;

/// `s` cut to `PREVIEW_NAME_CHARS` characters (never inside one).
fn cap_name(s: String) -> String {
    match s.char_indices().nth(PREVIEW_NAME_CHARS) {
        Some((i, _)) => s[..i].to_string(),
        None => s,
    }
}

/// The names of the visible marks near a position (`?1`..`?4`: lat and lon
/// bounds). The `+` keeps the planner off the `import_id` index, so it uses
/// `idx_waypoints_pos`. Public for the test that checks its query plan.
#[doc(hidden)]
pub const MOVED_MARK_SCAN_SQL: &str = "SELECT name FROM waypoints WHERE +import_id IS NULL
         AND lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4";

/// A mark's name for matching, in 16 bytes, so the preview need not keep
/// the name (up to 4 KiB) of each of 100,000 marks. `base` is the hash of
/// the name without a trailing `-Dup-YYYY-MM-DD`; `full` of the name as it is.
#[derive(Clone, Copy, Debug)]
struct NameKey {
    base: u64,
    full: u64,
}

fn hash_str(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// `name` without a trailing `-Dup-YYYY-MM-DD`.
fn strip_dup_suffix(name: &str) -> &str {
    const LEN: usize = "-Dup-YYYY-MM-DD".len();
    let b = name.as_bytes();
    if b.len() >= LEN {
        let tail = &b[b.len() - LEN..];
        let digits = |r: std::ops::Range<usize>| tail[r].iter().all(u8::is_ascii_digit);
        if tail.starts_with(b"-Dup-")
            && digits(5..9)
            && tail[9] == b'-'
            && digits(10..12)
            && tail[12] == b'-'
            && digits(13..15)
        {
            return &name[..name.len() - LEN];
        }
    }
    name
}

impl NameKey {
    fn of(name: &str) -> NameKey {
        NameKey {
            base: hash_str(name),
            full: hash_str(name),
        }
    }
    /// The key of a stored name: `base` is that of the name with its
    /// `-Dup-` date taken off.
    fn of_stored(name: &str) -> NameKey {
        NameKey {
            base: hash_str(strip_dup_suffix(name)),
            full: hash_str(name),
        }
    }
}

/// What to do with a mark whose id may be known (§2.5 "Duplicates").
#[derive(Debug, PartialEq, Eq)]
enum MarkMatch {
    /// Unknown id: insert it as it is.
    Insert,
    /// The same mark is already there.
    Skip,
    /// A known id elsewhere: new id.
    NewId,
    /// A known id elsewhere with the same name: new id and `-Dup-` name.
    NewIdDup,
    /// Only from `mark_lookup`: the id is known at another place, so the
    /// slower `mark_scan` must say whether a copy is there. It carries the
    /// stored name.
    NeedScan(String),
}

/// Decide for a mark, in two steps: `mark_lookup` is one indexed read; when
/// it answers `NeedScan`, `mark_scan` searches by position (indexed by
/// `idx_waypoints_pos`, so it is quick and may run in the import's paced
/// write transaction). `own` is the id of the running import: its hidden rows count, other hidden rows
/// (a crash's leftovers, waiting for the cleanup) never match.
fn mark_match(
    conn: &Connection,
    id: Uuid,
    key: NameKey,
    pos: LatLon,
    own: Option<&str>,
) -> Result<MarkMatch> {
    match mark_lookup(conn, id, pos, own)? {
        MarkMatch::NeedScan(ename) => mark_scan(conn, key, pos, &ename),
        m => Ok(m),
    }
}

fn mark_lookup(conn: &Connection, id: Uuid, pos: LatLon, own: Option<&str>) -> Result<MarkMatch> {
    let existing = conn
        .prepare_cached("SELECT lat, lon, name, import_id FROM waypoints WHERE id = ?1")?
        .query_row([id.to_string()], |r| {
            Ok((
                LatLon {
                    lat: r.get(0)?,
                    lon: r.get(1)?,
                },
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .optional()?;
    let Some((epos, ename, tag)) = existing else {
        return Ok(MarkMatch::Insert);
    };
    if tag.as_deref().is_some_and(|t| Some(t) != own) {
        return Ok(MarkMatch::NewId);
    }
    if same_pos(epos, pos) {
        return Ok(MarkMatch::Skip);
    }
    Ok(MarkMatch::NeedScan(ename))
}

fn mark_scan(conn: &Connection, key: NameKey, pos: LatLon, ename: &str) -> Result<MarkMatch> {
    // A copy an earlier import made of this very mark: visible, at the
    // file's position, with its name or its `-Dup-` name.
    let mut stmt = conn.prepare_cached(MOVED_MARK_SCAN_SQL)?;
    let names = stmt.query_map(
        params![
            pos.lat - 1e-6,
            pos.lat + 1e-6,
            pos.lon - 1e-6,
            pos.lon + 1e-6
        ],
        |r| r.get::<_, String>(0),
    )?;
    for n in names {
        let n = n?;
        // The file's name with a -Dup- date added, or exactly the file's
        // name (which may itself end in a -Dup- date).
        let stored = NameKey::of_stored(&n);
        if stored.base == key.base || stored.full == key.full {
            return Ok(MarkMatch::Skip);
        }
    }
    Ok(if NameKey::of_stored(ename).full == key.full {
        MarkMatch::NewIdDup
    } else {
        MarkMatch::NewId
    })
}

/// What to do with a route whose id may be known.
#[derive(Debug, PartialEq, Eq)]
enum RouteMatch {
    Insert,
    /// Same id, same point count, same first and last point.
    Skip,
    NewId,
}

fn route_match(
    conn: &Connection,
    id: Uuid,
    count: usize,
    first: LatLon,
    last: LatLon,
) -> Result<RouteMatch> {
    let key = id.to_string();
    let tag = conn
        .prepare_cached("SELECT import_id FROM routes WHERE id = ?1")?
        .query_row([&key], |r| r.get::<_, Option<String>>(0))
        .optional()?;
    match tag {
        None => return Ok(RouteMatch::Insert),
        // Hidden: not the user's route.
        Some(Some(_)) => return Ok(RouteMatch::NewId),
        Some(None) => {}
    }
    let n: i64 = conn
        .prepare_cached("SELECT COUNT(*) FROM route_points WHERE route_id = ?1")?
        .query_row([&key], |r| r.get(0))?;
    if n as usize != count {
        return Ok(RouteMatch::NewId);
    }
    let end = |order: &str| -> Result<Option<LatLon>> {
        Ok(conn
            .prepare_cached(&format!(
                "SELECT lat, lon FROM route_points WHERE route_id = ?1
                 ORDER BY idx {order} LIMIT 1"
            ))?
            .query_row([&key], |r| {
                Ok(LatLon {
                    lat: r.get(0)?,
                    lon: r.get(1)?,
                })
            })
            .optional()?)
    };
    let same = end("ASC")?.is_some_and(|p| same_pos(p, first))
        && end("DESC")?.is_some_and(|p| same_pos(p, last));
    Ok(if same {
        RouteMatch::Skip
    } else {
        RouteMatch::NewId
    })
}

fn is_constraint(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _)
        if f.code == rusqlite::ErrorCode::ConstraintViolation)
}

/// A stored track's size and ends, to tell a duplicate.
struct Signature {
    count: usize,
    first: LatLon,
    last: LatLon,
}

/// The visible track `key` (not one still being imported), or `None`.
fn track_signature(conn: &Connection, key: &str) -> Result<Option<Signature>> {
    let stored = conn
        .query_row(
            "SELECT points FROM tracks WHERE id = ?1 AND import_id IS NULL",
            [key],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?;
    let Some(stored) = stored else {
        return Ok(None);
    };
    // `tracks.points` is kept up to date by every append and by the backfill.
    // Only a row not filled in yet is counted (a slow read: the caller must
    // not hold a write transaction).
    let count = match stored {
        Some(n) => n.max(0) as usize,
        None => {
            let mut count = 0usize;
            for table in ["track_points", "track_points2"] {
                let n: i64 = conn.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE track_id = ?1"),
                    [key],
                    |r| r.get(0),
                )?;
                count += n as usize;
            }
            count
        }
    };
    let end = |tables: [&str; 2], order: &str| -> Result<Option<LatLon>> {
        for table in tables {
            let p = conn
                .query_row(
                    &format!(
                        "SELECT lat, lon FROM {table} WHERE track_id = ?1
                         ORDER BY seq {order} LIMIT 1"
                    ),
                    [key],
                    |r| {
                        Ok(LatLon {
                            lat: r.get(0)?,
                            lon: r.get(1)?,
                        })
                    },
                )
                .optional()?;
            if p.is_some() {
                return Ok(p);
            }
        }
        Ok(None)
    };
    // Old points come first, new ones last (see `SCHEMA_V4`).
    let first = end(["track_points", "track_points2"], "ASC")?;
    let last = end(["track_points2", "track_points"], "DESC")?;
    Ok(match (first, last) {
        (Some(first), Some(last)) => Some(Signature { count, first, last }),
        _ => None,
    })
}

// ---- Preview ----

struct RouteInfo {
    index: usize,
    name: String,
    id: Uuid,
    points: usize,
    /// First and last point; `None` for a route with no points.
    ends: Option<(LatLon, LatLon)>,
}

struct TrackInfo {
    index: usize,
    name: String,
    id: Uuid,
    count: usize,
    first: Option<LatLon>,
    last: Option<LatLon>,
}

/// Keeps names and counts only, never the parsed items.
#[derive(Default)]
struct PreviewSink {
    /// Index, display name (cut), id, position and the name's key.
    marks: Vec<(usize, String, Uuid, LatLon, NameKey)>,
    routes: Vec<RouteInfo>,
    tracks: Vec<TrackInfo>,
    problems: Vec<String>,
}

impl GpxSink for PreviewSink {
    fn waypoint(&mut self, index: usize, p: GpxPoint) -> std::result::Result<(), SinkStop> {
        let name = display_name(p.name.as_deref(), "Mark", index);
        let key = NameKey::of(&name);
        self.marks
            .push((index, cap_name(name), id_for(p.guid.as_deref()), p.pos, key));
        Ok(())
    }
    fn route(&mut self, index: usize, r: GpxRoute) -> std::result::Result<(), SinkStop> {
        let name = cap_name(display_name(r.name.as_deref(), "Route", index));
        let ends = r
            .points
            .first()
            .zip(r.points.last())
            .map(|(a, b)| (a.pos, b.pos));
        self.routes.push(RouteInfo {
            index,
            name,
            id: id_for(r.guid.as_deref()),
            points: r.points.len(),
            ends,
        });
        Ok(())
    }
    fn track_start(&mut self, index: usize, t: GpxTrackHead) -> std::result::Result<(), SinkStop> {
        self.tracks.push(TrackInfo {
            index,
            name: cap_name(display_name(t.name.as_deref(), "Track", index)),
            id: id_for(t.guid.as_deref()),
            count: 0,
            first: None,
            last: None,
        });
        Ok(())
    }
    fn track_point(
        &mut self,
        _segment: u32,
        pos: LatLon,
        _time: Option<DateTime<Utc>>,
    ) -> std::result::Result<(), SinkStop> {
        if let Some(t) = self.tracks.last_mut() {
            t.count += 1;
            t.first.get_or_insert(pos);
            t.last = Some(pos);
        }
        Ok(())
    }
    fn track_end(&mut self) -> std::result::Result<(), SinkStop> {
        Ok(())
    }
    fn problem(&mut self, p: Problem) {
        self.problems.push(p.text);
    }
}

/// Marks looked up per lock of `aux`: small, so list calls never wait long.
const PREVIEW_BATCH: usize = 500;

/// Bytes of item names the preview keeps in memory while it checks for
/// duplicates (test hook for the memory bound).
#[doc(hidden)]
pub fn preview_retained_name_bytes(path: &Path) -> Result<usize> {
    let mut sink = PreviewSink::default();
    read_file(path, &Limits::default(), &mut sink).map_err(|e| from_gpx(&file_name(path), e))?;
    Ok(sink.marks.iter().map(|m| m.1.capacity()).sum::<usize>()
        + sink.routes.iter().map(|r| r.name.capacity()).sum::<usize>()
        + sink.tracks.iter().map(|t| t.name.capacity()).sum::<usize>())
}

pub(crate) fn preview(path: &Path, aux: &Aux) -> Result<GpxPreview> {
    let name = file_name(path);
    let mut sink = PreviewSink::default();
    // No engine lock while parsing.
    let summary = read_file(path, &Limits::default(), &mut sink).map_err(|e| from_gpx(&name, e))?;
    let mut waypoints = Vec::with_capacity(sink.marks.len());
    for batch in sink.marks.chunks(PREVIEW_BATCH) {
        let aux = aux.get()?;
        for (index, mark_name, id, pos, key) in batch {
            let skip = mark_match(aux.conn(), *id, *key, *pos, None)? == MarkMatch::Skip;
            waypoints.push(PreviewItem {
                index: *index,
                name: mark_name.clone(),
                points: 1,
                skip_reason: skip.then(|| ALREADY.into()),
            });
        }
    }
    let mut routes = Vec::with_capacity(sink.routes.len());
    for batch in sink.routes.chunks(PREVIEW_BATCH) {
        let aux = aux.get()?;
        for RouteInfo {
            index,
            name: route_name,
            id,
            points,
            ends,
        } in batch
        {
            let skip_reason = match ends {
                None => Some("no valid points".to_string()),
                Some((first, last)) => (route_match(aux.conn(), *id, *points, *first, *last)?
                    == RouteMatch::Skip)
                    .then(|| ALREADY.to_string()),
            };
            routes.push(PreviewItem {
                index: *index,
                name: route_name.clone(),
                points: *points,
                skip_reason,
            });
        }
    }
    let mut tracks = Vec::with_capacity(sink.tracks.len());
    for batch in sink.tracks.chunks(PREVIEW_BATCH) {
        let aux = aux.get()?;
        for t in batch {
            let duplicate = if t.count < 2 {
                Some("fewer than 2 points".to_string())
            } else {
                let sig = track_signature(aux.conn(), &t.id.to_string())?;
                sig.filter(|s| {
                    s.count == t.count
                        && t.first.is_some_and(|f| same_pos(s.first, f))
                        && t.last.is_some_and(|l| same_pos(s.last, l))
                })
                .map(|_| ALREADY.to_string())
            };
            tracks.push(PreviewItem {
                index: t.index,
                name: t.name.clone(),
                points: t.count,
                skip_reason: duplicate,
            });
        }
    }
    Ok(GpxPreview {
        file_name: name,
        waypoints,
        routes,
        tracks,
        problems: sink.problems,
        truncated: summary.truncated,
    })
}

// ---- Import ----

/// A write transaction stays open at most this long before it is committed.
const MAX_TX_OPEN: std::time::Duration = std::time::Duration::from_millis(50);

/// Lines of `skipped` kept; the rest are counted.
const MAX_SKIPPED_LINES: usize = 200;

/// A box that grows with the points added.
#[derive(Clone, Copy)]
struct BoundsAcc(Option<Bounds>);

impl BoundsAcc {
    fn add(&mut self, p: LatLon) {
        self.0 = Some(match self.0 {
            None => Bounds {
                south: p.lat,
                west: p.lon,
                north: p.lat,
                east: p.lon,
            },
            Some(b) => Bounds {
                south: b.south.min(p.lat),
                west: b.west.min(p.lon),
                north: b.north.max(p.lat),
                east: b.east.max(p.lon),
            },
        });
    }
    fn merge(&mut self, o: &BoundsAcc) {
        if let Some(b) = o.0 {
            self.add(LatLon {
                lat: b.south,
                lon: b.west,
            });
            self.add(LatLon {
                lat: b.north,
                lon: b.east,
            });
        }
    }
}

/// The track being written.
struct OpenTrack {
    /// Not selected: its points are read and dropped.
    skip: bool,
    id: Uuid,
    key: String,
    name: String,
    /// A visible track of the same id, to tell a duplicate at the end.
    known: Option<Signature>,
    count: usize,
    first: Option<LatLon>,
    last: Option<LatLon>,
    /// The segment of `last`.
    last_segment: u32,
    started: Option<DateTime<Utc>>,
    length_nm: f64,
    bounds: BoundsAcc,
}

impl OpenTrack {
    fn skipped() -> OpenTrack {
        OpenTrack {
            skip: true,
            id: Uuid::nil(),
            key: String::new(),
            name: String::new(),
            known: None,
            count: 0,
            first: None,
            last: None,
            last_segment: 0,
            started: None,
            length_nm: 0.0,
            bounds: BoundsAcc(None),
        }
    }
}

struct ImportSink<'a> {
    store: Store,
    import_id: String,
    now: DateTime<Utc>,
    today: String,
    hooks: &'a ImportHooks,
    waypoints: HashSet<usize>,
    routes: HashSet<usize>,
    tracks: HashSet<usize>,
    /// Items of each kind the file holds (highest index + 1), to notice a
    /// file that changed since the preview.
    seen: [usize; 3],
    in_tx: bool,
    /// When the open transaction began.
    opened: Option<std::time::Instant>,
    pending: usize,
    written: usize,
    imported: [usize; 3],
    skipped: Vec<String>,
    skipped_more: usize,
    skipped_count: usize,
    bounds: BoundsAcc,
    track: Option<OpenTrack>,
    /// The real error behind a `SinkStop`.
    error: Option<EngineError>,
    /// The crash hook fired: leave the hidden rows, as a crash would.
    crashed: bool,
    /// The database's WAL file, synced after each commit (see the module
    /// docs). `None` if it could not be opened: then the next commit on a
    /// FULL connection syncs it instead.
    wal: Option<std::fs::File>,
    /// The WAL is past the checkpoint size: checkpoint after this commit.
    checkpoint_due: std::sync::Arc<AtomicBool>,
}

impl ImportSink<'_> {
    fn begin(&mut self) -> Result<()> {
        if !self.in_tx {
            self.store.conn().execute_batch("BEGIN IMMEDIATE")?;
            self.in_tx = true;
            self.opened = Some(std::time::Instant::now());
        }
        Ok(())
    }

    fn commit(&mut self) -> Result<()> {
        if self.in_tx {
            self.store.conn().execute_batch("COMMIT")?;
            self.in_tx = false;
            self.opened = None;
            self.pending = 0;
            self.sync_wal();
            // With the write lock free; other writers go on meanwhile.
            if self.checkpoint_due.swap(false, Ordering::Relaxed)
                && let Err(e) = crate::checkpoint::run_own(self.store.conn())
            {
                eprintln!("dhruva: an import checkpoint failed: {e}");
            }
        }
        Ok(())
    }

    /// Put the commits so far on the disk, with the write lock free: other
    /// writers go on meanwhile, and a FULL commit on the engine's
    /// connection (which holds `core`) then finds little left to flush. A
    /// failure is only logged: the rows are committed, and the next FULL
    /// commit syncs them.
    fn sync_wal(&mut self) {
        if let Some(f) = &self.wal {
            match f.sync_data() {
                Ok(()) => {
                    self.hooks.wal_syncs.fetch_add(1, Ordering::Relaxed);
                }
                Err(e) => {
                    eprintln!(
                        "dhruva: could not sync the database log after an import commit: {e}"
                    );
                    self.wal = None;
                }
            }
        }
    }

    /// The write lock is held for milliseconds, never for as long as the
    /// parser takes: a transaction open for `MAX_TX_OPEN` is committed
    /// (and the writers waiting get their turn). Called from every
    /// callback, written or not, so a skipped item or a long run of
    /// unselected points cannot keep a transaction open.
    fn pace(&mut self) -> Result<()> {
        if self.opened.is_some_and(|t| t.elapsed() >= MAX_TX_OPEN) {
            self.commit()?;
            std::thread::sleep(DELETE_YIELD);
        }
        Ok(())
    }

    /// Count `n` rows written; commit a full chunk, then let waiting
    /// writers in.
    fn rows(&mut self, n: usize) -> Result<()> {
        self.pending += n;
        self.written += n;
        self.hooks.rows.store(self.written, Ordering::Relaxed);
        if self.written > self.hooks.fail_after.load(Ordering::SeqCst) {
            self.hooks.fail_after.store(usize::MAX, Ordering::SeqCst);
            return Err(EngineError::Store("injected import failure".into()));
        }
        if self.in_tx && self.written >= self.hooks.pause_at.load(Ordering::SeqCst) {
            self.hooks.pause_at.store(usize::MAX, Ordering::SeqCst);
            let pause = self
                .hooks
                .pause
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(pause) = pause {
                pause();
            }
        }
        if self.pending >= DELETE_CHUNK {
            self.commit()?;
            std::thread::sleep(DELETE_YIELD);
            Ok(())
        } else {
            self.pace()
        }
    }

    /// An item or point left out: told, and counted.
    fn skip(&mut self, line: String) {
        self.skipped_count += 1;
        self.note(line);
    }

    /// A line for the report (capped); not counted.
    fn note(&mut self, line: String) {
        if self.skipped.len() < MAX_SKIPPED_LINES {
            self.skipped.push(line);
        } else {
            self.skipped_more += 1;
        }
    }

    fn stop(&mut self, e: EngineError) -> SinkStop {
        let msg = e.to_string();
        self.error.get_or_insert(e);
        SinkStop(msg)
    }

    fn do_waypoint(&mut self, index: usize, p: GpxPoint) -> Result<()> {
        self.hooks.calls.fetch_add(1, Ordering::Relaxed);
        self.seen[0] = self.seen[0].max(index + 1);
        if !self.waypoints.contains(&index) {
            return Ok(());
        }
        let name = display_name(p.name.as_deref(), "Mark", index);
        let wanted = id_for(p.guid.as_deref());
        // Both reads are indexed, so they run in the paced transaction like
        // any other row, and moved marks batch like new ones.
        let key = NameKey::of(&name);
        let found = mark_match(self.store.conn(), wanted, key, p.pos, Some(&self.import_id))?;
        let (mut id, name) = match found {
            MarkMatch::Skip => {
                self.skip(format!("mark \"{name}\": {ALREADY}"));
                return Ok(());
            }
            MarkMatch::Insert => (wanted, name),
            MarkMatch::NewId => (Uuid::new_v4(), name),
            MarkMatch::NewIdDup => (Uuid::new_v4(), format!("{name}-Dup-{}", self.today)),
            MarkMatch::NeedScan(_) => unreachable!("mark_match scans"),
        };
        let note = non_empty(p.desc).or(non_empty(p.cmt));
        let sym = non_empty(p.sym);
        let created = p.time.as_ref().map(format_time);
        self.begin()?;
        for attempt in 0..2 {
            let r = self
                .store
                .conn()
                .prepare_cached(
                    "INSERT INTO waypoints (id, name, lat, lon, sym, note, created, import_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?
                .execute(params![
                    id.to_string(),
                    name,
                    p.pos.lat,
                    p.pos.lon,
                    sym,
                    note,
                    created,
                    self.import_id
                ]);
            match r {
                Ok(_) => break,
                // The id was taken since the lookup (the user saved a mark):
                // a plain INSERT never overwrites it. Once more, new id.
                Err(e) if attempt == 0 && is_constraint(&e) => {
                    id = Uuid::new_v4();
                }
                Err(e) => return Err(e.into()),
            }
        }
        self.imported[0] += 1;
        self.bounds.add(p.pos);
        self.rows(1)
    }

    fn do_route(&mut self, index: usize, r: GpxRoute) -> Result<()> {
        self.hooks.calls.fetch_add(1, Ordering::Relaxed);
        self.seen[1] = self.seen[1].max(index + 1);
        if !self.routes.contains(&index) {
            return Ok(());
        }
        let name = display_name(r.name.as_deref(), "Route", index);
        if r.points.is_empty() {
            self.skip(format!("route \"{name}\": no valid points"));
            return Ok(());
        }
        let wanted = id_for(r.guid.as_deref());
        // The comparison reads a stored route; do it outside a write
        // transaction (routes are few, so closing one costs little).
        self.commit()?;
        let (first, last) = (r.points[0].pos, r.points[r.points.len() - 1].pos);
        let mut id = match route_match(self.store.conn(), wanted, r.points.len(), first, last)? {
            RouteMatch::Skip => {
                self.skip(format!("route \"{name}\": {ALREADY}"));
                return Ok(());
            }
            RouteMatch::Insert => wanted,
            RouteMatch::NewId => Uuid::new_v4(),
        };
        self.begin()?;
        for attempt in 0..2 {
            let r = self
                .store
                .conn()
                .prepare_cached("INSERT INTO routes (id, name, import_id) VALUES (?1, ?2, ?3)")?
                .execute(params![id.to_string(), name, self.import_id]);
            match r {
                Ok(_) => break,
                Err(e) if attempt == 0 && is_constraint(&e) => id = Uuid::new_v4(),
                Err(e) => return Err(e.into()),
            }
        }
        let key = id.to_string();
        self.rows(1)?;
        for (i, p) in r.points.iter().enumerate() {
            // A chunk may have been committed.
            self.begin()?;
            self.store
                .conn()
                .prepare_cached(
                    "INSERT INTO route_points (route_id, idx, wp_id, name, lat, lon)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute(params![
                    key,
                    i as i64,
                    id_for(p.guid.as_deref()).to_string(),
                    display_name(p.name.as_deref(), "Point", i),
                    p.pos.lat,
                    p.pos.lon
                ])?;
            self.bounds.add(p.pos);
            self.rows(1)?;
        }
        self.imported[1] += 1;
        Ok(())
    }

    fn do_track_start(&mut self, index: usize, t: GpxTrackHead) -> Result<()> {
        self.hooks.calls.fetch_add(1, Ordering::Relaxed);
        self.seen[2] = self.seen[2].max(index + 1);
        if !self.tracks.contains(&index) {
            self.track = Some(OpenTrack::skipped());
            return Ok(());
        }
        let wanted = id_for(t.guid.as_deref());
        // The comparison reads a stored track; do it outside a write
        // transaction (tracks are few, so closing one costs little).
        self.commit()?;
        let tag = self
            .store
            .conn()
            .query_row(
                "SELECT import_id FROM tracks WHERE id = ?1",
                [wanted.to_string()],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?;
        let (id, known) = match tag {
            None => (wanted, None),
            // A visible track: this one gets a new id, and is dropped at
            // its end if it turns out to be the same track.
            Some(None) => (
                Uuid::new_v4(),
                track_signature(self.store.conn(), &wanted.to_string())?,
            ),
            // A hidden row (an unfinished import, or this file's own
            // earlier track): a new id, no comparison.
            Some(Some(_)) => (Uuid::new_v4(), None),
        };
        let name = display_name(t.name.as_deref(), "Track", index);
        let mut id = id;
        self.begin()?;
        for attempt in 0..2 {
            let r = self
                .store
                .conn()
                .prepare_cached(
                    "INSERT INTO tracks (id, name, started, length_nm, points, import_id)
                     VALUES (?1, ?2, ?3, 0.0, 0, ?4)",
                )?
                .execute(params![
                    id.to_string(),
                    name,
                    format_time(&self.now),
                    self.import_id
                ]);
            match r {
                Ok(_) => break,
                Err(e) if attempt == 0 && is_constraint(&e) => id = Uuid::new_v4(),
                Err(e) => return Err(e.into()),
            }
        }
        let key = id.to_string();
        self.track = Some(OpenTrack {
            skip: false,
            id,
            key,
            name,
            known,
            count: 0,
            first: None,
            last: None,
            last_segment: 0,
            started: None,
            length_nm: 0.0,
            bounds: BoundsAcc(None),
        });
        self.rows(1)
    }

    fn do_track_point(
        &mut self,
        segment: u32,
        pos: LatLon,
        time: Option<DateTime<Utc>>,
    ) -> Result<()> {
        self.hooks.calls.fetch_add(1, Ordering::Relaxed);
        if self.track.as_ref().is_none_or(|t| t.skip) {
            return Ok(());
        }
        self.begin()?;
        let Some(t) = self.track.as_mut() else {
            return Ok(());
        };
        self.store
            .conn()
            .prepare_cached(
                "INSERT INTO track_points2 (track_id, lat, lon, time, segment, import_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                t.key,
                pos.lat,
                pos.lon,
                time.as_ref().map(format_time),
                segment,
                self.import_id
            ])?;
        // The gap between two segments is not sailed.
        if let Some(prev) = t.last
            && t.last_segment == segment
        {
            t.length_nm += distance_nm(prev, pos);
        }
        t.last_segment = segment;
        t.count += 1;
        t.first.get_or_insert(pos);
        t.last = Some(pos);
        if t.started.is_none() {
            t.started = time;
        }
        t.bounds.add(pos);
        self.rows(1)
    }

    fn do_track_end(&mut self) -> Result<()> {
        let Some(t) = self.track.take() else {
            return Ok(());
        };
        if t.skip {
            return Ok(());
        }
        let same_as_known = t.known.as_ref().is_some_and(|k| {
            k.count == t.count
                && t.first.is_some_and(|f| same_pos(k.first, f))
                && t.last.is_some_and(|l| same_pos(k.last, l))
        });
        if t.count < 2 || same_as_known {
            // Drop what was written for it, in chunks (it can be large).
            self.commit()?;
            self.store.delete_track(t.id)?;
            let why = if t.count < 2 {
                "fewer than 2 points"
            } else {
                ALREADY
            };
            self.skip(format!("track \"{}\": {why}", t.name));
            return Ok(());
        }
        self.begin()?;
        self.store
            .conn()
            .prepare_cached(
                "UPDATE tracks SET points = ?2, length_nm = ?3, started = ?4 WHERE id = ?1",
            )?
            .execute(params![
                t.key,
                t.count as i64,
                t.length_nm,
                format_time(&t.started.unwrap_or(self.now))
            ])?;
        self.imported[2] += 1;
        self.bounds.merge(&t.bounds);
        self.rows(1)
    }

    /// The file is read to its end: check the selection, then make the
    /// rows visible in one last transaction.
    fn finish(&mut self, file: &str) -> Result<()> {
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        self.commit()?;
        let sets = [&self.waypoints, &self.routes, &self.tracks];
        for (set, seen) in sets.iter().zip(self.seen) {
            if set.iter().any(|i| *i >= seen) {
                return Err(file_error(file, "the file changed since the preview"));
            }
        }
        if self.hooks.crash.swap(false, Ordering::SeqCst) {
            self.crashed = true;
            return Err(EngineError::Store(
                "simulated crash before the last commit".into(),
            ));
        }
        // Make the rows visible. A small import does it in one transaction
        // (all or nothing). A huge one (100,000 marks) would hold the write
        // lock for too long, so it does it a chunk at a time; a crash part
        // way then leaves part of the import (the rest is cleaned up).
        let parents: usize = self.imported.iter().sum();
        if parents <= BATCH_START {
            self.begin()?;
            for table in ["waypoints", "routes", "tracks"] {
                let n = self.store.conn().execute(
                    &format!("UPDATE {table} SET import_id = NULL WHERE import_id = ?1"),
                    [&self.import_id],
                )?;
                crate::store::slow_rows(n);
            }
            return self.commit();
        }
        // A statement cannot be cut short, so the chunk is sized by the time
        // the last one took (see `Batcher`), not by a row count.
        let mut batch = Batcher::new(DELETE_CHUNK);
        for table in ["tracks", "routes", "waypoints"] {
            loop {
                let size = batch.size();
                self.begin()?;
                let t = std::time::Instant::now();
                let n = self.store.conn().execute(
                    &format!(
                        "UPDATE {table} SET import_id = NULL WHERE rowid IN
                         (SELECT rowid FROM {table} WHERE import_id = ?1 LIMIT ?2)"
                    ),
                    params![self.import_id, size as i64],
                )?;
                crate::store::slow_rows(n);
                self.commit()?;
                batch.observe(t.elapsed());
                if n < size {
                    break;
                }
                std::thread::sleep(DELETE_YIELD);
            }
        }
        Ok(())
    }

    /// Delete everything this import wrote, in chunks, with the pause
    /// between them. A failure here is logged: the rows are hidden, and the
    /// next start deletes them.
    fn abort(&mut self) {
        if self.in_tx {
            let _ = self.store.conn().execute_batch("ROLLBACK");
            self.in_tx = false;
        }
        let ids = [self.import_id.clone()];
        let mut batch = Batcher::new(DELETE_CHUNK);
        loop {
            let t = std::time::Instant::now();
            let r = self.store.delete_unfinished_imports(batch.size(), &ids);
            batch.observe(t.elapsed());
            match r {
                Ok(0) => break,
                Ok(_) => std::thread::sleep(DELETE_YIELD),
                Err(e) => {
                    eprintln!("dhruva: could not remove a failed import's rows: {e}");
                    break;
                }
            }
        }
    }
}

impl ImportSink<'_> {
    /// Pace the transaction, then run one callback; the real error is kept
    /// and only its text goes back to the reader.
    fn run(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<()>,
    ) -> std::result::Result<(), SinkStop> {
        let r = self.pace().and_then(|()| f(self));
        r.map_err(|e| self.stop(e))
    }
}

impl GpxSink for ImportSink<'_> {
    fn waypoint(&mut self, index: usize, p: GpxPoint) -> std::result::Result<(), SinkStop> {
        self.run(|s| s.do_waypoint(index, p))
    }
    fn route(&mut self, index: usize, r: GpxRoute) -> std::result::Result<(), SinkStop> {
        self.run(|s| s.do_route(index, r))
    }
    fn track_start(&mut self, index: usize, t: GpxTrackHead) -> std::result::Result<(), SinkStop> {
        self.run(|s| s.do_track_start(index, t))
    }
    fn track_point(
        &mut self,
        segment: u32,
        pos: LatLon,
        time: Option<DateTime<Utc>>,
    ) -> std::result::Result<(), SinkStop> {
        self.run(|s| s.do_track_point(segment, pos, time))
    }
    fn track_end(&mut self) -> std::result::Result<(), SinkStop> {
        self.run(|s| s.do_track_end())
    }
    fn problem(&mut self, p: Problem) {
        self.skipped_count += p.skipped;
        self.note(p.text);
        // A failure to commit surfaces at the next callback or the end.
        if let Err(e) = self.pace() {
            self.error.get_or_insert(e);
        }
    }
}

pub(crate) fn import(
    path: &Path,
    sel: &GpxSelection,
    db_path: &Path,
    now: DateTime<Utc>,
    hooks: &ImportHooks,
) -> Result<GpxImportReport> {
    hooks.rows.store(0, Ordering::Relaxed);
    hooks.calls.store(0, Ordering::Relaxed);
    hooks.wal_syncs.store(0, Ordering::Relaxed);
    if sel.waypoints.is_empty() && sel.routes.is_empty() && sel.tracks.is_empty() {
        return Ok(GpxImportReport::default());
    }
    let name = file_name(path);
    // A connection of its own: neither `core` nor `aux` is held.
    let mut store = Store::open(db_path)?;
    // This connection holds no engine lock: it checkpoints itself, between
    // two transactions (issue #43).
    let checkpoint_due = std::sync::Arc::new(AtomicBool::new(false));
    crate::checkpoint::install_own(store.conn_mut(), checkpoint_due.clone())?;
    // Commits on this connection do not wait for the disk (see the module
    // docs): an fsync under the write lock is what held it for 300-450 ms
    // on slow storage (issue #40).
    store.conn().pragma_update(None, "synchronous", "NORMAL")?;
    // SQLite takes no locks on the WAL file itself, so a handle of our own
    // is safe to open and close. It exists while the engine's connections
    // are open.
    let mut wal_path = db_path.as_os_str().to_owned();
    wal_path.push("-wal");
    let wal = match std::fs::File::open(&wal_path) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("dhruva: could not open the database log to sync imports: {e}");
            None
        }
    };
    let mut sink = ImportSink {
        store,
        import_id: Uuid::new_v4().to_string(),
        now,
        today: now.format("%Y-%m-%d").to_string(),
        hooks,
        waypoints: sel.waypoints.iter().copied().collect(),
        routes: sel.routes.iter().copied().collect(),
        tracks: sel.tracks.iter().copied().collect(),
        seen: [0; 3],
        in_tx: false,
        opened: None,
        pending: 0,
        written: 0,
        imported: [0; 3],
        skipped: Vec::new(),
        skipped_more: 0,
        skipped_count: 0,
        bounds: BoundsAcc(None),
        track: None,
        error: None,
        crashed: false,
        wal,
        checkpoint_due,
    };
    let outcome = match read_file(path, &Limits::default(), &mut sink) {
        Ok(summary) => sink.finish(&name).map(|()| summary.truncated),
        // The sink's own error is the real one (`Stopped` only carries its text).
        Err(e) => Err(sink.error.take().unwrap_or_else(|| from_gpx(&name, e))),
    };
    match outcome {
        Ok(truncated) => {
            if sink.skipped_more > 0 {
                let more = sink.skipped_more;
                sink.skipped.push(format!("{more} more not listed"));
            }
            Ok(GpxImportReport {
                waypoints: sink.imported[0],
                routes: sink.imported[1],
                tracks: sink.imported[2],
                skipped: sink.skipped,
                skipped_count: sink.skipped_count,
                bounds: sink.bounds.0,
                truncated,
            })
        }
        Err(e) => {
            if !sink.crashed {
                sink.abort();
            }
            Err(e)
        }
    }
}

// ---- Export ----

/// Track points read per lock of `aux`.
const EXPORT_PAGE: usize = 5_000;

/// The ids to export, as a set, or `None` for all.
fn wanted(sel: &Option<Vec<Uuid>>) -> Option<HashSet<Uuid>> {
    sel.as_ref().map(|v| v.iter().copied().collect())
}

fn wants(set: &Option<HashSet<Uuid>>, id: Uuid) -> bool {
    set.as_ref().is_none_or(|s| s.contains(&id))
}

/// A position GPX can hold: a longitude outside -180..180 is wrapped into
/// it; anything still not finite or out of range gives `None`.
fn clean_pos(p: LatLon) -> Option<LatLon> {
    if !p.lat.is_finite() || !p.lon.is_finite() || !(-90.0..=90.0).contains(&p.lat) {
        return None;
    }
    let lon = if (-180.0..=180.0).contains(&p.lon) {
        p.lon
    } else {
        (p.lon + 180.0).rem_euclid(360.0) - 180.0
    };
    (-180.0..=180.0)
        .contains(&lon)
        .then_some(LatLon { lat: p.lat, lon })
}

pub(crate) fn export_point_count(aux: &Aux, sel: &ExportSelection) -> Result<usize> {
    let tracks = wanted(&sel.tracks);
    let list = aux.get()?.list_tracks()?;
    Ok(list
        .iter()
        .filter(|t| wants(&tracks, t.id))
        .map(|t| t.points)
        .sum())
}

type PointPage = Vec<(i64, LatLon, Option<DateTime<Utc>>, u32)>;

/// Up to `EXPORT_PAGE` points of a track after `after_seq`, from `table`.
fn track_page(conn: &Connection, table: &str, key: &str, after_seq: i64) -> Result<PointPage> {
    let segment = if table == "track_points2" {
        "segment"
    } else {
        "0"
    };
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT seq, lat, lon, time, {segment} FROM {table}
         WHERE track_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3"
    ))?;
    let rows = stmt.query_map(params![key, after_seq, EXPORT_PAGE as i64], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            LatLon {
                lat: r.get(1)?,
                lon: r.get(2)?,
            },
            r.get::<_, Option<String>>(3)?,
            r.get::<_, u32>(4)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, pos, time, segment) = row?;
        out.push((
            seq,
            pos,
            time.as_deref().map(parse_time).transpose()?,
            segment,
        ));
    }
    Ok(out)
}

/// Removes the temp file unless it was renamed into place.
struct TempFile {
    path: std::path::PathBuf,
    armed: bool,
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub(crate) fn export(aux: &Aux, sel: &ExportSelection, path: &Path) -> Result<usize> {
    let name = file_name(path);
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let tmp = dir.join(format!(".{name}.{}.tmp", Uuid::new_v4().simple()));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| file_error(&name, e))?;
    // From here on, any early return removes the temp file.
    let mut guard = TempFile {
        path: tmp,
        armed: true,
    };
    let (skipped, file) = write_export(aux, sel, file, &name)?;
    file.sync_all().map_err(|e| file_error(&name, e))?;
    drop(file);
    std::fs::rename(&guard.path, path).map_err(|e| file_error(&name, e))?;
    guard.armed = false;
    Ok(skipped)
}

/// Marks read per page by the export.
const EXPORT_MARK_PAGE: usize = 1000;

/// Stream the selection into `file`; returns the number of items left out
/// and the flushed file.
fn write_export(
    aux: &Aux,
    sel: &ExportSelection,
    file: std::fs::File,
    name: &str,
) -> Result<(usize, std::fs::File)> {
    let io = |e: std::io::Error| file_error(name, e);
    let creator = format!("Dhruva {}", env!("CARGO_PKG_VERSION"));
    let mut w =
        GpxWriter::new(std::io::BufWriter::with_capacity(64 * 1024, file), &creator).map_err(io)?;
    let mut skipped = 0usize;

    // The marks in pages of 1,000 by rowid (the order they were saved in), taking `aux` for one page at a
    // time: the memory held stays small and the engine is never kept
    // waiting for the whole table.
    let want = wanted(&sel.waypoints);
    let mut last = 0i64;
    loop {
        let page = aux.get()?.waypoints_after(last, EXPORT_MARK_PAGE)?;
        let Some(end) = page.last() else { break };
        last = end.0;
        let full = page.len() == EXPORT_MARK_PAGE;
        for m in page
            .into_iter()
            .map(|(_, m)| m)
            .filter(|m| wants(&want, m.id))
        {
            let Some(pos) = clean_pos(m.pos) else {
                skipped += 1;
                continue;
            };
            w.waypoint(&GpxPoint {
                pos,
                name: Some(m.name),
                time: m.created,
                sym: m.sym,
                desc: m.note,
                cmt: None,
                guid: Some(m.id.to_string()),
            })
            .map_err(io)?;
        }
        if !full {
            break;
        }
    }

    let want = wanted(&sel.routes);
    let routes = aux.get()?.list_routes()?;
    for summary in routes.iter().filter(|r| wants(&want, r.id)) {
        let route = match aux.get()?.get_route(summary.id) {
            Ok(r) => r,
            // Deleted since the list was read.
            Err(EngineError::NotFound) => continue,
            Err(e) => return Err(e),
        };
        let mut points = Vec::with_capacity(route.points.len());
        for p in &route.points {
            match clean_pos(p.pos) {
                Some(pos) => points.push(GpxPoint {
                    pos,
                    name: Some(p.name.clone()),
                    time: None,
                    sym: None,
                    desc: None,
                    cmt: None,
                    guid: Some(p.id.to_string()),
                }),
                None => skipped += 1,
            }
        }
        w.route(&GpxRoute {
            name: Some(route.name),
            guid: Some(route.id.to_string()),
            points,
        })
        .map_err(io)?;
    }

    let want = wanted(&sel.tracks);
    let tracks = aux.get()?.list_tracks()?;
    for t in tracks.iter().filter(|t| wants(&want, t.id)) {
        let key = t.id.to_string();
        w.begin_track(&GpxTrackHead {
            name: Some(t.name.clone()),
            guid: Some(key.clone()),
        })
        .map_err(io)?;
        // Old points first, then the new table (see `SCHEMA_V4`).
        for table in ["track_points", "track_points2"] {
            let mut after = 0i64;
            loop {
                // `aux` is held for one page, never for the whole track.
                let page = track_page(aux.get()?.conn(), table, &key, after)?;
                let Some(last) = page.last() else { break };
                after = last.0;
                let full = page.len() >= EXPORT_PAGE;
                for (_, pos, time, segment) in page {
                    match clean_pos(pos) {
                        Some(pos) => w.track_point(segment, pos, time).map_err(io)?,
                        None => skipped += 1,
                    }
                }
                if !full {
                    break;
                }
            }
        }
        w.end_track().map_err(io)?;
    }

    let mut out = w.finish().map_err(io)?;
    out.flush().map_err(io)?;
    let file = out
        .into_inner()
        .map_err(|e| file_error(name, e.into_error()))?;
    Ok((skipped, file))
}
