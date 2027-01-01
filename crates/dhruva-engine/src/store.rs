// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};

use dhruva_charts::{ChartGroup, GroupElement};

use chrono::{DateTime, SecondsFormat, Utc};
use dhruva_core::{LatLon, distance_nm};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::data_slot::{MainOpenError, classify_main};
use crate::error::EngineError;
use crate::model::{
    MAX_EXACT_MARKS, MarkItem, MarkOrder, MarkView, MarksInView, Route, RouteSummary,
    StoredElement, Track, TrackPoint, TrackSummary, Waypoint,
};
use crate::safety_store::is_safety_key;
use crate::track_writer::TrackOp;

type Result<T> = std::result::Result<T, EngineError>;

/// The newest schema version this build accepts (`PRAGMA user_version`).
/// Version 5 means "the safety keys moved out"; only the split writes it.
const SCHEMA_VERSION: i64 = 5;
/// The setting that pairs this file with a safety store.
const SAFETY_STORE_ID_SETTING: &str = "safety_store_id";
/// The newest version of the tables. `migrate` builds up to here and never
/// writes 5.
const TABLES_VERSION: i64 = 4;

const SCHEMA_V1: &str = "
CREATE TABLE waypoints (
    id   TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    lat  REAL NOT NULL,
    lon  REAL NOT NULL
);
CREATE TABLE routes (
    id   TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL
);
CREATE TABLE route_points (
    route_id TEXT NOT NULL REFERENCES routes(id) ON DELETE CASCADE,
    idx      INTEGER NOT NULL,
    wp_id    TEXT NOT NULL,
    name     TEXT NOT NULL,
    lat      REAL NOT NULL,
    lon      REAL NOT NULL,
    PRIMARY KEY (route_id, idx)
);
CREATE TABLE tracks (
    id      TEXT PRIMARY KEY NOT NULL,
    name    TEXT NOT NULL,
    started TEXT NOT NULL
);
CREATE TABLE track_points (
    seq      INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    lat      REAL NOT NULL,
    lon      REAL NOT NULL,
    time     TEXT NOT NULL
);
CREATE INDEX idx_track_points_track ON track_points (track_id, seq);
CREATE TABLE settings (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
";

/// Chart groups. `elements` is JSON: `[{"path":..,"excluded":[..]}]`.
const SCHEMA_V2: &str = "
CREATE TABLE chart_groups (
    id       TEXT PRIMARY KEY NOT NULL,
    name     TEXT NOT NULL UNIQUE,
    sort     INTEGER NOT NULL,
    elements TEXT NOT NULL
);
";

/// Marks get a symbol, a note and a created time; tracks keep their length
/// and point count so a list does not walk every point. Old rows have NULL
/// there and are filled in later (see `Store::backfill_track_lengths`).
const SCHEMA_V3: &str = "
ALTER TABLE waypoints ADD COLUMN sym TEXT;
ALTER TABLE waypoints ADD COLUMN note TEXT;
ALTER TABLE waypoints ADD COLUMN created TEXT;
ALTER TABLE tracks ADD COLUMN length_nm REAL;
ALTER TABLE tracks ADD COLUMN points INTEGER;
";

/// Track points get an optional time and a segment number (GPX files may
/// have neither time nor one segment). New points go to `track_points2`;
/// `track_points` is left alone, so the upgrade copies nothing: a track's
/// points are the old table's rows, then the new table's (each by `seq`).
/// A non-NULL `import_id` marks a row of an import that has not finished;
/// lists and reads skip it, and `Store::delete_unfinished_imports` removes
/// what a crash left behind.
const SCHEMA_V4: &str = "
CREATE TABLE track_points2 (
    seq       INTEGER PRIMARY KEY AUTOINCREMENT,
    track_id  TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    lat       REAL NOT NULL,
    lon       REAL NOT NULL,
    time      TEXT,
    segment   INTEGER NOT NULL DEFAULT 0,
    import_id TEXT
);
CREATE INDEX idx_track_points2_track ON track_points2 (track_id, seq);
CREATE INDEX idx_track_points2_import ON track_points2 (import_id);
ALTER TABLE waypoints ADD COLUMN import_id TEXT;
ALTER TABLE routes ADD COLUMN import_id TEXT;
ALTER TABLE tracks ADD COLUMN import_id TEXT;
CREATE INDEX idx_waypoints_import ON waypoints (import_id);
CREATE INDEX idx_routes_import ON routes (import_id);
CREATE INDEX idx_tracks_import ON tracks (import_id);
CREATE INDEX idx_waypoints_pos ON waypoints (lat, lon);
";

/// Give `route_points` its `note` and `eta_ms` columns if it has none.
fn add_route_point_details(c: &rusqlite::Connection) -> rusqlite::Result<()> {
    let mut have = Vec::new();
    {
        let mut stmt = c.prepare("PRAGMA table_info(route_points)")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
        for r in rows {
            have.push(r?);
        }
    }
    for (name, ty) in [("note", "TEXT"), ("eta_ms", "INTEGER")] {
        if !have.iter().any(|h| h == name) {
            c.execute_batch(&format!("ALTER TABLE route_points ADD COLUMN {name} {ty}"))?;
        }
    }
    Ok(())
}

fn bad(what: &str, e: impl std::fmt::Display) -> EngineError {
    EngineError::Store(format!("bad {what} in database: {e}"))
}

fn group_from_row(id: String, name: String, elements: &str) -> Result<ChartGroup> {
    let stored: Vec<StoredElement> =
        serde_json::from_str(elements).map_err(|e| bad("chart group elements", e))?;
    Ok(ChartGroup {
        id,
        name,
        elements: stored
            .into_iter()
            .map(|e| GroupElement {
                path: e.path,
                excluded: e.excluded,
            })
            .collect(),
    })
}

fn parse_uuid(s: &str) -> Result<Uuid> {
    Uuid::parse_str(s).map_err(|e| bad("id", e))
}

pub(crate) fn parse_time(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| bad("time", e))
}

pub(crate) fn format_time(t: &DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

/// Latest track time stored: 9999-12-31T23:59:59.999Z (a later year is
/// written with a `+` that cannot be read back).
const MAX_TRACK_TIME_MS: i64 = 253_402_300_799_999;

/// Track times must be inside 1970..9999 (points without a time are
/// skipped). Order is not checked: real logs jump back (clock steps, merged
/// segments, restarts), and the length, the list and the GPX export all go
/// by point order.
pub fn check_track_times(t: &Track) -> std::result::Result<(), String> {
    for ms in t
        .points
        .iter()
        .filter_map(|p| p.time)
        .map(|t| t.timestamp_millis())
    {
        if !(0..=MAX_TRACK_TIME_MS).contains(&ms) {
            return Err("a track time is outside 1970 to 9999".into());
        }
    }
    Ok(())
}

/// Recorded points further apart in time than this start a new segment:
/// the track has a gap there.
const TRACK_GAP_AFTER: chrono::TimeDelta = chrono::TimeDelta::seconds(30);

/// The length of a track: nothing is added from one segment to the next.
pub(crate) fn track_length_nm(points: &[TrackPoint]) -> f64 {
    points
        .windows(2)
        .filter(|w| w[0].segment == w[1].segment)
        .map(|w| distance_nm(w[0].pos, w[1].pos))
        .sum()
}

fn path_length_nm(points: impl IntoIterator<Item = LatLon>) -> f64 {
    let mut total = 0.0;
    let mut prev: Option<LatLon> = None;
    for p in points {
        if let Some(q) = prev {
            total += distance_nm(q, p);
        }
        prev = Some(p);
    }
    total
}

fn wrap_lon(x: f64) -> f64 {
    (x + 180.0).rem_euclid(360.0) - 180.0
}

/// The longitude ranges of a box (two when it crosses 180°), its centre
/// longitude, its west edge wrapped to -180..180, and its width in degrees.
fn lon_ranges(west: f64, east: f64) -> (Vec<(f64, f64)>, f64, f64, f64) {
    let mut width = east - west;
    if width < 0.0 {
        width += 360.0;
    }
    if width >= 360.0 {
        return (vec![(-180.0, 180.0)], wrap_lon(west + 180.0), -180.0, 360.0);
    }
    let w = wrap_lon(west);
    let e = w + width;
    let clon = wrap_lon(w + width / 2.0);
    let ranges = if e > 180.0 {
        vec![(w, 180.0), (-180.0, e - 360.0)]
    } else {
        vec![(w, e)]
    };
    (ranges, clon, w, width)
}

/// SQL: the mark has a MOB symbol.
const MOB_MARK: &str = "(lower(COALESCE(sym, '')) IN ('mob', 'man overboard'))";

/// A mark this near an end of a new route names it.
const NAME_MARK_WITHIN_NM: f64 = 0.25;

/// A cluster cell's totals.
#[derive(Default)]
struct CellAcc {
    count: usize,
    min_lat: f64,
    max_lat: f64,
    min_d: f64,
    max_d: f64,
    sum_lat: f64,
    sum_d: f64,
    first_id: String,
}

/// A waypoint row as read from SQL, before its text is parsed.
struct WaypointRow(
    String,
    String,
    f64,
    f64,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn waypoint_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WaypointRow> {
    Ok(WaypointRow(
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
    ))
}

impl WaypointRow {
    fn into_waypoint(self) -> Result<Waypoint> {
        Ok(Waypoint {
            id: parse_uuid(&self.0)?,
            name: self.1,
            pos: LatLon {
                lat: self.2,
                lon: self.3,
            },
            sym: self.4,
            note: self.5,
            created: self.6.as_deref().map(parse_time).transpose()?,
            eta: None,
        })
    }
}

/// Append one point to track `id` on `conn` (inside the caller's
/// transaction) and keep the track's length and count up to date. `NotFound`
/// if the track does not exist; nothing is written then.
///
/// A `recorded` point takes its segment from the last stored point (one more
/// after a gap in time), whatever `p.segment` says. Judging by what is
/// stored also covers a restart and points the full queue dropped.
fn append_point_in(conn: &Connection, id: Uuid, p: &TrackPoint, recorded: bool) -> Result<()> {
    let key = id.to_string();
    // The last point of the new table, else of the old one (a track made
    // before v4 that has had no new point yet).
    let mut prev: Option<TrackPoint> = None;
    for table in TRACK_TABLES_NEWEST_FIRST {
        prev = conn
            .query_row(
                &format!(
                    "SELECT lat, lon, time, {} FROM {table} WHERE track_id = ?1
                     ORDER BY seq DESC LIMIT 1",
                    segment_column(table)
                ),
                [&key],
                |r| {
                    Ok(TrackPoint {
                        pos: LatLon {
                            lat: r.get(0)?,
                            lon: r.get(1)?,
                        },
                        // A time that cannot be read counts as no time.
                        time: r
                            .get::<_, Option<String>>(2)?
                            .and_then(|t| parse_time(&t).ok()),
                        segment: r.get(3)?,
                    })
                },
            )
            .optional()?;
        if prev.is_some() {
            break;
        }
    }
    let segment = if recorded {
        prev.as_ref().map_or(0, |q| {
            let gap = q
                .time
                .zip(p.time)
                .is_some_and(|(a, b)| (b - a).abs() > TRACK_GAP_AFTER);
            q.segment.saturating_add(u32::from(gap))
        })
    } else {
        p.segment
    };
    // INSERT..SELECT adds the row only when the track exists.
    let n = conn.execute(
        "INSERT INTO track_points2 (track_id, lat, lon, time, segment)
         SELECT id, ?2, ?3, ?4, ?5 FROM tracks WHERE id = ?1",
        params![
            key,
            p.pos.lat,
            p.pos.lon,
            p.time.as_ref().map(format_time),
            segment
        ],
    )?;
    if n == 0 {
        return Err(EngineError::NotFound);
    }
    let step = prev
        .filter(|q| q.segment == segment)
        .map_or(0.0, |q| distance_nm(q.pos, p.pos));
    conn.execute(
        "UPDATE tracks SET points = points + 1, length_nm = length_nm + ?2 WHERE id = ?1",
        params![key, step],
    )?;
    Ok(())
}

fn upsert_waypoint(conn: &Connection, w: &Waypoint) -> Result<()> {
    conn.execute(
        "INSERT INTO waypoints (id, name, lat, lon, sym, note, created)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
             name = ?2, lat = ?3, lon = ?4, sym = ?5, note = ?6, created = ?7",
        params![
            w.id.to_string(),
            w.name,
            w.pos.lat,
            w.pos.lon,
            w.sym,
            w.note,
            w.created.as_ref().map(format_time)
        ],
    )?;
    Ok(())
}

/// What `Store::walk_track` found.
struct TrackWalk {
    length_nm: f64,
    count: i64,
    last_seq: i64,
    /// The last point and its segment.
    last: Option<(LatLon, u32)>,
}

/// The segment of a row: the old table has none.
fn segment_column(table: &str) -> &'static str {
    if table == "track_points2" {
        "segment"
    } else {
        "0"
    }
}

/// Switch to WAL (stored in the file, so later opens find it on). The
/// switch needs an exclusive lock and SQLite does not call the busy handler
/// for it, so while another connection opens the same new file it is
/// retried for up to the busy timeout.
pub(crate) fn enable_wal(
    conn: &Connection,
    timeout: std::time::Duration,
) -> rusqlite::Result<String> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        // journal_mode returns a row, so query it rather than execute it.
        match conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0)) {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DatabaseBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r => return r,
        }
    }
}

/// How long to wait for another connection's lock.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The tables holding track points, newest first. A track's points are read
/// in the opposite order (see `SCHEMA_V4`).
const TRACK_TABLES_NEWEST_FIRST: [&str; 2] = ["track_points2", "track_points"];

/// Track points deleted per transaction, and the pause between chunks that
/// lets waiting writers (the recorder, the anchor and MOB saves) in.
pub(crate) const DELETE_CHUNK: usize = 5_000;
pub(crate) const DELETE_YIELD: std::time::Duration = std::time::Duration::from_millis(50);

/// A big batch (a delete or reveal chunk) is sized by the time it takes,
/// not by a row count: the write lock is held for a batch plus its commit,
/// and a slow CPU makes a row count worth many times the milliseconds. A
/// MOB save waits only 250 ms for the lock. Batches start small, halve when
/// one runs over `BATCH_TARGET` and double (up to the cap) when one is fast.
pub(crate) const BATCH_START: usize = 500;
const BATCH_MIN: usize = 50;
const BATCH_TARGET: std::time::Duration = std::time::Duration::from_millis(25);

pub(crate) struct Batcher {
    size: usize,
    max: usize,
}

impl Batcher {
    /// Batches of at most `max` rows.
    pub(crate) fn new(max: usize) -> Batcher {
        Batcher {
            size: BATCH_START.min(max).max(1),
            max,
        }
    }

    /// Rows for the next batch.
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// Learn from a batch that took `took` (statement and commit).
    pub(crate) fn observe(&mut self, took: std::time::Duration) {
        if took > BATCH_TARGET {
            self.size = (self.size / 2).max(BATCH_MIN.min(self.max)).max(1);
        } else if took < BATCH_TARGET / 2 {
            self.size = (self.size * 2).min(self.max);
        }
    }
}

static TEST_ROW_COST_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Test hook: make every row of a big batch (a delete or reveal chunk) cost
/// `ns` more while its transaction is open, as on a slow CPU. 0 is off.
/// Global: set it only while holding the timing tests' lock.
#[doc(hidden)]
pub fn set_test_row_cost_ns(ns: u64) {
    TEST_ROW_COST_NS.store(ns, std::sync::atomic::Ordering::SeqCst);
}

/// The test hook's delay for a batch of `rows`, inside its transaction.
pub(crate) fn slow_rows(rows: usize) {
    let ns = TEST_ROW_COST_NS.load(std::sync::atomic::Ordering::Relaxed);
    if ns > 0 && rows > 0 {
        std::thread::sleep(std::time::Duration::from_nanos(ns * rows as u64));
    }
}

/// Persistent storage in one SQLite file (WAL mode).
///
/// `Send` but not `Sync`: the engine keeps it behind a `Mutex`.
pub struct Store {
    conn: Connection,
    /// Test hook: `set_setting` and `delete_setting` fail while set.
    fail_setting_writes: std::cell::Cell<bool>,
    /// A time limit for the reads of one connection (the plugins').
    budget: ReadBudget,
}

/// A time limit on reads, for the connection the plugins read through.
/// `set` starts the clock; SQLite's progress handler stops a statement that
/// runs past it, and the row loops ask [`ReadBudget::check`]. Only the one
/// thread that uses the connection sets it.
#[derive(Clone)]
struct ReadBudget {
    base: std::time::Instant,
    /// Nanoseconds after `base` when the read must be over; 0 for no limit.
    deadline_ns: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl ReadBudget {
    fn new() -> Self {
        ReadBudget {
            base: std::time::Instant::now(),
            deadline_ns: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    fn set(&self, limit: Option<std::time::Duration>) {
        let ns = limit.map_or(0, |d| {
            let end = self.base.elapsed().saturating_add(d);
            u64::try_from(end.as_nanos()).unwrap_or(u64::MAX).max(1)
        });
        self.deadline_ns
            .store(ns, std::sync::atomic::Ordering::Release);
    }

    fn expired(&self) -> bool {
        let d = self.deadline_ns.load(std::sync::atomic::Ordering::Acquire);
        d != 0 && u64::try_from(self.base.elapsed().as_nanos()).unwrap_or(u64::MAX) >= d
    }

    fn check(&self) -> Result<()> {
        if self.expired() {
            Err(EngineError::Store("the read took too long".into()))
        } else {
            Ok(())
        }
    }
}

/// A track read for a plugin: its name and the points kept, as
/// `(utc_ms, position)`.
pub struct ThinnedTrack {
    pub name: String,
    pub points: Vec<(i64, LatLon)>,
}

impl Store {
    /// The connection, for the GPX import and export, which keep their own
    /// SQL in `gpx.rs`.
    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Open or create the database at `path`, migrating the schema.
    pub fn open(path: &Path) -> Result<Store> {
        Ok(Store::open_checked(path)?)
    }

    /// [`Store::open`], telling a file that is not a database, or damaged,
    /// from one that is locked and from other failures.
    pub(crate) fn open_checked(path: &Path) -> std::result::Result<Store, MainOpenError> {
        let mut conn = Connection::open(path).map_err(classify_main)?;
        // Checkpoints run on the checkpoint thread, never inside a commit.
        crate::checkpoint::install(&mut conn).map_err(classify_main)?;
        conn.busy_timeout(BUSY_TIMEOUT).map_err(classify_main)?;
        conn.pragma_update(None, "foreign_keys", true)
            .map_err(classify_main)?;
        let mode = enable_wal(&conn, BUSY_TIMEOUT).map_err(classify_main)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(MainOpenError::Other(EngineError::Store(format!(
                "could not enable WAL (journal mode is {mode})"
            ))));
        }
        // Set explicitly (WAL's default is NORMAL): with FULL every commit is
        // on disk before it returns. The armed anchor watch is restored from
        // the `anchor` setting after a crash or power loss, so a lost commit
        // could leave the boat unwatched.
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(classify_main)?;
        let mut store = Store {
            conn,
            fail_setting_writes: std::cell::Cell::new(false),
            budget: ReadBudget::new(),
        };
        store.migrate()?;
        Ok(store)
    }

    /// Open a main file that already exists and has been set up by the
    /// engine (never creates it, never migrates), waiting `busy` at most for
    /// any lock. For the track writer.
    pub(crate) fn open_existing(path: &Path, busy: std::time::Duration) -> Result<Store> {
        if !path.exists() {
            return Err(EngineError::Store("the data file is missing".into()));
        }
        let mut conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        crate::checkpoint::install(&mut conn)?;
        conn.busy_timeout(busy)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let mode = enable_wal(&conn, busy)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(EngineError::Store(format!(
                "could not enable WAL (journal mode is {mode})"
            )));
        }
        conn.pragma_update(None, "synchronous", "FULL")?;
        Ok(Store {
            conn,
            fail_setting_writes: std::cell::Cell::new(false),
            budget: ReadBudget::new(),
        })
    }

    /// Make this connection stop a read that runs past its budget (see
    /// [`Store::set_read_budget`]). For the plugins' connection only.
    pub fn limit_reads(&mut self) -> Result<()> {
        let b = self.budget.clone();
        // Looked at every 1000 steps of the statement.
        self.conn
            .progress_handler(1000, Some(move || b.expired()))?;
        Ok(())
    }

    /// Start (`Some`) or end (`None`) the clock for one read. A read still
    /// running after `limit` is interrupted, and [`Store::read_expired`]
    /// says so.
    pub fn set_read_budget(&self, limit: Option<std::time::Duration>) {
        self.budget.set(limit);
    }

    pub fn read_expired(&self) -> bool {
        self.budget.expired()
    }

    /// Read the schema version and upgrade it in one IMMEDIATE transaction
    /// (the write lock is taken first), so two processes opening a new file
    /// at once cannot both see version 0 and both create the tables.
    fn migrate(&mut self) -> std::result::Result<(), MainOpenError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(classify_main)?;
        let version: i64 = tx
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(classify_main)?;
        if version > SCHEMA_VERSION {
            return Err(MainOpenError::Other(EngineError::Store(format!(
                "database schema version {version} is newer than this app supports ({SCHEMA_VERSION})"
            ))));
        }
        if version < 1 {
            tx.execute_batch(SCHEMA_V1).map_err(classify_main)?;
            tx.pragma_update(None, "user_version", 1)
                .map_err(classify_main)?;
        }
        if version < 2 {
            tx.execute_batch(SCHEMA_V2).map_err(classify_main)?;
            tx.pragma_update(None, "user_version", 2)
                .map_err(classify_main)?;
        }
        if version < 3 {
            tx.execute_batch(SCHEMA_V3).map_err(classify_main)?;
            tx.pragma_update(None, "user_version", 3)
                .map_err(classify_main)?;
        }
        if version < TABLES_VERSION {
            tx.execute_batch(SCHEMA_V4).map_err(classify_main)?;
            tx.pragma_update(None, "user_version", TABLES_VERSION)
                .map_err(classify_main)?;
        }
        // Route points keep a note and an ETA (route drafts from a
        // plugin). Two nullable columns, added once; no version moves, so an
        // older build still opens the file (it names its columns, and
        // ignores these).
        add_route_point_details(&tx).map_err(classify_main)?;
        tx.commit().map_err(classify_main)?;
        Ok(())
    }

    // Chart groups.

    /// All groups, in list order.
    pub fn list_chart_groups(&self) -> Result<Vec<ChartGroup>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, elements FROM chart_groups ORDER BY sort, rowid")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, elements) = row?;
            out.push(group_from_row(id, name, &elements)?);
        }
        Ok(out)
    }

    pub fn get_chart_group(&self, id: &str) -> Result<Option<ChartGroup>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, name, elements FROM chart_groups WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(id, name, elements)| group_from_row(id, name, &elements))
            .transpose()
    }

    /// Insert (last in the list) or update by id. The name must be
    /// non-blank and not used by another group (case-insensitive). The
    /// group is stored as given: the caller normalises its paths.
    pub fn save_chart_group(&mut self, g: &ChartGroup) -> Result<()> {
        let name = g.name.trim();
        if name.is_empty() {
            return Err(EngineError::InvalidInput(
                "group name must not be blank".into(),
            ));
        }
        let elements: Vec<StoredElement> = g
            .elements
            .iter()
            .map(|e| StoredElement {
                path: e.path.clone(),
                excluded: e.excluded.clone(),
            })
            .collect();
        let json =
            serde_json::to_string(&elements).map_err(|e| EngineError::Store(e.to_string()))?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let wanted = name.to_lowercase();
            let mut stmt = tx.prepare("SELECT id, name FROM chart_groups")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (id, other) = row?;
                if id != g.id && other.trim().to_lowercase() == wanted {
                    return Err(EngineError::InvalidInput(format!(
                        "a group named {other:?} already exists"
                    )));
                }
            }
        }
        let last: i64 = tx.query_row(
            "SELECT COALESCE(MAX(sort), -1) FROM chart_groups",
            [],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO chart_groups (id, name, sort, elements) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = ?2, elements = ?4",
            params![g.id, name, last + 1, json],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Deleting a group that does not exist is not an error.
    pub fn delete_chart_group(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM chart_groups WHERE id = ?1", [id])?;
        Ok(())
    }

    // Stand-alone waypoints.

    pub fn save_waypoint(&self, w: &Waypoint) -> Result<()> {
        upsert_waypoint(&self.conn, w)
    }

    /// Up to `limit` marks with a rowid above `after`, in rowid (saving)
    /// order, each with its rowid: the key of a page-by-page read, such as
    /// the export's.
    pub fn waypoints_after(&self, after: i64, limit: usize) -> Result<Vec<(i64, Waypoint)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT rowid, id, name, lat, lon, sym, note, created FROM waypoints
             WHERE import_id IS NULL AND rowid > ?1 ORDER BY rowid LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![after, i64::try_from(limit).unwrap_or(i64::MAX)],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    WaypointRow(
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                    ),
                ))
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            let (rowid, w) = row?;
            out.push((rowid, w.into_waypoint()?));
        }
        Ok(out)
    }

    pub fn list_waypoints(&self) -> Result<Vec<Waypoint>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, lat, lon, sym, note, created FROM waypoints
             WHERE import_id IS NULL ORDER BY rowid",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, lat, lon, sym, note, created) = row?;
            out.push(Waypoint {
                id: parse_uuid(&id)?,
                name,
                pos: LatLon { lat, lon },
                sym,
                note,
                created: created.as_deref().map(parse_time).transpose()?,
                eta: None,
            });
        }
        Ok(out)
    }

    /// One mark by id (hidden import rows are not found).
    pub fn get_waypoint(&self, id: Uuid) -> Result<Option<Waypoint>> {
        self.conn
            .query_row(
                "SELECT id, name, lat, lon, sym, note, created FROM waypoints
                 WHERE id = ?1 AND import_id IS NULL",
                [id.to_string()],
                waypoint_row,
            )
            .optional()?
            .map(WaypointRow::into_waypoint)
            .transpose()
    }

    /// Marks inside the box, nearest the box centre first, at most `limit`,
    /// and how many marks the box holds in all. A box with `west > east`
    /// crosses 180° and is split into two ranges. Hidden import rows are
    /// left out. Uses `idx_waypoints_pos`.
    pub fn marks_in_box(
        &self,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        limit: usize,
    ) -> Result<(Vec<Waypoint>, usize)> {
        if !(south.is_finite() && west.is_finite() && north.is_finite() && east.is_finite()) {
            return Err(EngineError::InvalidInput("the box is not a number".into()));
        }
        let (ranges, clon, _, _) = lon_ranges(west, east);
        let clat = (south + north) / 2.0;
        let cos2 = clat.to_radians().cos().powi(2);
        let mut total = 0usize;
        let mut found: Vec<(f64, Waypoint)> = Vec::new();
        for (lo, hi) in ranges {
            let n: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM waypoints
                 WHERE import_id IS NULL AND lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4",
                params![south, north, lo, hi],
                |r| r.get(0),
            )?;
            total += usize::try_from(n).unwrap_or(0);
            let mut stmt = self.conn.prepare(
                "SELECT id, name, lat, lon, sym, note, created,
                        (lat - ?5) * (lat - ?5)
                          + MIN(ABS(lon - ?6), 360.0 - ABS(lon - ?6))
                            * MIN(ABS(lon - ?6), 360.0 - ABS(lon - ?6)) * ?7 AS d
                 FROM waypoints
                 WHERE import_id IS NULL AND lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4
                 ORDER BY d, rowid LIMIT ?8",
            )?;
            let rows = stmt.query_map(
                params![south, north, lo, hi, clat, clon, cos2, limit as i64],
                |r| Ok((waypoint_row(r)?, r.get::<_, f64>(7)?)),
            )?;
            for row in rows {
                let (raw, d) = row?;
                found.push((d, raw.into_waypoint()?));
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.truncate(limit);
        Ok((found.into_iter().map(|(_, w)| w).collect(), total))
    }

    /// The marks in view: all of them up to `MAX_EXACT_MARKS`; above that,
    /// clusters on a grid of screen cells (one mark alone in a cell stays a
    /// mark). Marks with a MOB symbol are never clustered. A cell is `cell_px` wide on a 256 px Web
    /// Mercator world at `zoom`; its height is the same in degrees, scaled
    /// by the cosine of the view's middle latitude.
    pub fn marks_in_view(&self, view: &MarkView) -> Result<MarksInView> {
        let MarkView {
            south,
            west,
            north,
            east,
            zoom,
            cell_px,
        } = *view;
        if ![south, west, north, east, zoom, cell_px]
            .iter()
            .all(|x| x.is_finite())
        {
            return Err(EngineError::InvalidInput("the view is not a number".into()));
        }
        let (ranges, _, w0, _) = lon_ranges(west, east);
        let mut total = 0usize;
        for &(lo, hi) in &ranges {
            let n: i64 = self.conn.query_row(
                "SELECT COUNT(*) FROM waypoints
                 WHERE import_id IS NULL AND lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4",
                params![south, north, lo, hi],
                |r| r.get(0),
            )?;
            total += usize::try_from(n).unwrap_or(0);
        }
        if total <= MAX_EXACT_MARKS {
            let (marks, _) = self.marks_in_box(south, west, north, east, MAX_EXACT_MARKS)?;
            return Ok(MarksInView {
                items: marks.into_iter().map(MarkItem::Mark).collect(),
                total,
            });
        }
        let zoom = zoom.clamp(0.0, 30.0);
        let cell_lon = cell_px.clamp(8.0, 512.0) * 360.0 / (256.0 * zoom.exp2());
        let cell_lat = cell_lon * ((south + north) / 2.0).to_radians().cos().max(0.05);
        // Marks that are never clustered: MOB symbols. (Route points are not
        // marks: the chart draws the followed route itself, above the marks.)
        let mut items = Vec::new();
        let mut cells: std::collections::HashMap<(i64, i64), CellAcc> = Default::default();
        for (k, &(lo, hi)) in ranges.iter().enumerate() {
            // Longitude counted from the box's west edge, so cells carry on
            // over 180°.
            let off = if k == 0 { -w0 } else { 360.0 - w0 };
            let mut stmt = self.conn.prepare(&format!(
                "SELECT id, name, lat, lon, sym, note, created FROM waypoints
                 WHERE import_id IS NULL AND lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4
                   AND {MOB_MARK} LIMIT 1000"
            ))?;
            let rows = stmt.query_map(params![south, north, lo, hi], waypoint_row)?;
            for row in rows {
                items.push(MarkItem::Mark(row?.into_waypoint()?));
            }
            let mut stmt = self.conn.prepare(&format!(
                "SELECT CAST((lon + ?5) / ?6 AS INTEGER) AS cx,
                        CAST((lat - ?1) / ?7 AS INTEGER) AS cy,
                        COUNT(*), MIN(lat), MAX(lat), MIN(lon + ?5), MAX(lon + ?5),
                        SUM(lat), SUM(lon + ?5), MIN(id)
                 FROM waypoints
                 WHERE import_id IS NULL AND lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4
                   AND NOT {MOB_MARK}
                 GROUP BY cx, cy"
            ))?;
            let mut rows = stmt.query(params![south, north, lo, hi, off, cell_lon, cell_lat])?;
            while let Some(r) = rows.next()? {
                let key = (r.get::<_, i64>(0)?, r.get::<_, i64>(1)?);
                let n = usize::try_from(r.get::<_, i64>(2)?).unwrap_or(0);
                let (min_lat, max_lat, min_d, max_d): (f64, f64, f64, f64) =
                    (r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?);
                let (sum_lat, sum_d): (f64, f64) = (r.get(7)?, r.get(8)?);
                let id: String = r.get(9)?;
                let c = cells.entry(key).or_default();
                if c.count == 0 {
                    c.min_lat = min_lat;
                    c.max_lat = max_lat;
                    c.min_d = min_d;
                    c.max_d = max_d;
                    c.first_id = id;
                } else {
                    c.min_lat = c.min_lat.min(min_lat);
                    c.max_lat = c.max_lat.max(max_lat);
                    c.min_d = c.min_d.min(min_d);
                    c.max_d = c.max_d.max(max_d);
                }
                c.count += n;
                c.sum_lat += sum_lat;
                c.sum_d += sum_d;
            }
        }
        for c in cells.into_values() {
            if c.count == 1 {
                let w: WaypointRow = self.conn.query_row(
                    "SELECT id, name, lat, lon, sym, note, created FROM waypoints WHERE id = ?1",
                    [&c.first_id],
                    waypoint_row,
                )?;
                items.push(MarkItem::Mark(w.into_waypoint()?));
                continue;
            }
            let n = c.count as f64;
            let cw = wrap_lon(w0 + c.min_d);
            items.push(MarkItem::Cluster {
                center: LatLon {
                    lat: c.sum_lat / n,
                    lon: wrap_lon(w0 + c.sum_d / n),
                },
                count: c.count,
                south: c.min_lat,
                west: cw,
                north: c.max_lat,
                east: cw + (c.max_d - c.min_d),
            });
        }
        Ok(MarksInView { items, total })
    }

    /// One page of marks in `order`, and how many match `query` (a name
    /// search) in all. Imported rows still being written are left out.
    pub fn list_marks_page(
        &self,
        offset: usize,
        limit: usize,
        query: Option<&str>,
        order: MarkOrder,
    ) -> Result<(Vec<Waypoint>, usize)> {
        let pattern = query.filter(|q| !q.is_empty()).map(|q| {
            format!(
                "%{}%",
                q.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            )
        });
        let by = match order {
            MarkOrder::Newest => "rowid DESC",
            MarkOrder::Name => "name COLLATE NOCASE, id",
            MarkOrder::Near(at) => {
                return self.marks_page_near(offset, limit, pattern.as_deref(), at);
            }
        };
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM waypoints
             WHERE import_id IS NULL AND (?1 IS NULL OR name LIKE ?1 ESCAPE '\\')",
            params![pattern],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, name, lat, lon, sym, note, created FROM waypoints
             WHERE import_id IS NULL AND (?1 IS NULL OR name LIKE ?1 ESCAPE '\\')
             ORDER BY {by} LIMIT ?2 OFFSET ?3"
        ))?;
        let rows = stmt.query_map(params![pattern, limit as i64, offset as i64], |r| {
            waypoint_row(r)
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?.into_waypoint()?);
        }
        Ok((out, usize::try_from(n).unwrap_or(0)))
    }

    /// The nearest first. Only what the order needs is read for every mark;
    /// whole rows only for the page, so a large set stays light.
    fn marks_page_near(
        &self,
        offset: usize,
        limit: usize,
        pattern: Option<&str>,
        from: LatLon,
    ) -> Result<(Vec<Waypoint>, usize)> {
        if !((-90.0..=90.0).contains(&from.lat) && (-180.0..=180.0).contains(&from.lon)) {
            return Err(EngineError::InvalidInput(
                "the place to measure from is not on the earth".into(),
            ));
        }
        let mut stmt = self.conn.prepare(
            "SELECT rowid, lat, lon, name, id FROM waypoints
             WHERE import_id IS NULL AND (?1 IS NULL OR name LIKE ?1 ESCAPE '\\')",
        )?;
        let mut all = stmt
            .query_map(params![pattern], |r| {
                let pos = LatLon {
                    lat: r.get(1)?,
                    lon: r.get(2)?,
                };
                Ok((
                    distance_nm(from, pos),
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(0)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        all.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut one = self.conn.prepare(
            "SELECT id, name, lat, lon, sym, note, created FROM waypoints WHERE rowid = ?1",
        )?;
        let mut out = Vec::new();
        for (_, _, _, rowid) in all.iter().skip(offset).take(limit) {
            // Deleted since the first read: left out of this page.
            if let Some(row) = one.query_row([rowid], waypoint_row).optional()? {
                out.push(row.into_waypoint()?);
            }
        }
        Ok((out, all.len()))
    }

    /// Deleting a waypoint that does not exist is not an error.
    pub fn delete_waypoint(&self, id: Uuid) -> Result<()> {
        self.conn
            .execute("DELETE FROM waypoints WHERE id = ?1", [id.to_string()])?;
        Ok(())
    }

    // Routes.

    /// Insert or replace a route and all its points, atomically. IMMEDIATE:
    /// the write lock is taken at the start, so another process cannot
    /// slip in between and make the upgrade from read to write fail.
    pub fn save_route(&mut self, r: &Route) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = r.id.to_string();
        tx.execute(
            "INSERT INTO routes (id, name) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET name = ?2",
            params![id, r.name],
        )?;
        tx.execute("DELETE FROM route_points WHERE route_id = ?1", [&id])?;
        {
            let mut ins = tx.prepare(
                "INSERT INTO route_points (route_id, idx, wp_id, name, lat, lon, note, eta_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (i, p) in r.points.iter().enumerate() {
                ins.execute(params![
                    id,
                    i as i64,
                    p.id.to_string(),
                    p.name,
                    p.pos.lat,
                    p.pos.lon,
                    p.note,
                    p.eta.map(|t| t.timestamp_millis())
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Give a route a new name; its points are not touched. `NotFound` if
    /// there is no such route.
    pub fn rename_route(&self, id: Uuid, name: &str) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE routes SET name = ?2 WHERE id = ?1 AND import_id IS NULL",
            params![id.to_string(), name],
        )?;
        if n == 0 {
            return Err(EngineError::NotFound);
        }
        Ok(())
    }

    /// The name for a new route from `from` to `to`, after the marks at its
    /// ends, else `fallback`; with a number if a route has that name.
    pub fn suggest_route_name(&self, from: LatLon, to: LatLon, fallback: &str) -> Result<String> {
        let base = match (self.mark_near(from)?, self.mark_near(to)?) {
            (Some((a, name)), Some((b, _))) if a == b => format!("{name} round trip"),
            (Some((_, a)), Some((_, b))) => format!("{a} to {b}"),
            (Some((_, a)), None) => format!("From {a}"),
            (None, Some((_, b))) => format!("To {b}"),
            (None, None) => fallback.to_string(),
        };
        let mut stmt = self
            .conn
            .prepare("SELECT 1 FROM routes WHERE name = ?1 AND import_id IS NULL")?;
        let mut name = base.clone();
        let mut n = 1u32;
        while stmt.exists([&name])? {
            n += 1;
            name = format!("{base} ({n})");
        }
        Ok(name)
    }

    /// The id and name of the mark nearest to `at`, within
    /// [`NAME_MARK_WITHIN_NM`]. MOB marks and blank names never count.
    fn mark_near(&self, at: LatLon) -> Result<Option<(String, String)>> {
        if !(at.lat.is_finite() && at.lon.is_finite()) {
            return Err(EngineError::InvalidInput(
                "the position is not a number".into(),
            ));
        }
        // A box that surely holds the circle; the distance decides.
        let dlat = NAME_MARK_WITHIN_NM / 60.0 * 1.1;
        let (south, north) = (at.lat - dlat, at.lat + dlat);
        // A degree of longitude is shortest at the box's poleward side.
        let cos = south.abs().max(north.abs()).min(90.0).to_radians().cos();
        let dlon = (dlat / cos.max(1e-9)).min(180.0);
        let (ranges, ..) = lon_ranges(at.lon - dlon, at.lon + dlon);
        let mut best: Option<(f64, String, String)> = None;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, name, lat, lon FROM waypoints
             WHERE import_id IS NULL AND lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4
               AND NOT {MOB_MARK}
             ORDER BY rowid"
        ))?;
        for (lo, hi) in ranges {
            let mut rows = stmt.query(params![south, north, lo, hi])?;
            while let Some(r) = rows.next()? {
                let pos = LatLon {
                    lat: r.get(2)?,
                    lon: r.get(3)?,
                };
                let d = distance_nm(at, pos);
                let name: String = r.get(1)?;
                if d <= NAME_MARK_WITHIN_NM
                    && !name.trim().is_empty()
                    && best.as_ref().is_none_or(|b| d < b.0)
                {
                    best = Some((d, r.get(0)?, name.trim().to_string()));
                }
            }
        }
        Ok(best.map(|(_, id, name)| (id, name)))
    }

    fn route_points(&self, id: &str) -> Result<Vec<Waypoint>> {
        let mut stmt = self.conn.prepare(
            "SELECT wp_id, name, lat, lon, note, eta_ms FROM route_points
             WHERE route_id = ?1 ORDER BY idx",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<i64>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (wp_id, name, lat, lon, note, eta_ms) = row?;
            out.push(Waypoint {
                id: parse_uuid(&wp_id)?,
                name,
                pos: LatLon { lat, lon },
                sym: None,
                note,
                created: None,
                eta: eta_ms.and_then(chrono::DateTime::from_timestamp_millis),
            });
        }
        Ok(out)
    }

    pub fn get_route(&self, id: Uuid) -> Result<Route> {
        let key = id.to_string();
        let name: String = self
            .conn
            .query_row(
                "SELECT name FROM routes WHERE id = ?1 AND import_id IS NULL",
                [&key],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(EngineError::NotFound)?;
        Ok(Route {
            id,
            name,
            points: self.route_points(&key)?,
        })
    }

    pub fn list_routes(&self) -> Result<Vec<RouteSummary>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM routes WHERE import_id IS NULL ORDER BY rowid")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (key, name) = row?;
            let pts = self.route_points(&key)?;
            out.push(RouteSummary {
                id: parse_uuid(&key)?,
                name,
                length_nm: path_length_nm(pts.iter().map(|p| p.pos)),
                points: pts.len(),
            });
        }
        Ok(out)
    }

    /// One page of route summaries (oldest first) and the number of routes.
    /// The points are read one at a time to measure the length, never kept.
    pub fn list_routes_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<RouteSummary>, usize)> {
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM routes WHERE import_id IS NULL",
            [],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT id, name FROM routes WHERE import_id IS NULL
             ORDER BY rowid LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit as i64, offset as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            self.budget.check()?;
            let (key, name) = row?;
            let mut pts = self
                .conn
                .prepare("SELECT lat, lon FROM route_points WHERE route_id = ?1 ORDER BY idx")?;
            let mut prev: Option<LatLon> = None;
            let (mut length_nm, mut count) = (0.0, 0usize);
            let mut it = pts.query([&key])?;
            while let Some(r) = it.next()? {
                if count % 256 == 255 {
                    self.budget.check()?;
                }
                let p = LatLon {
                    lat: r.get(0)?,
                    lon: r.get(1)?,
                };
                if let Some(q) = prev {
                    length_nm += distance_nm(q, p);
                }
                prev = Some(p);
                count += 1;
            }
            out.push(RouteSummary {
                id: parse_uuid(&key)?,
                name,
                length_nm,
                points: count,
            });
        }
        Ok((out, usize::try_from(total).unwrap_or(0)))
    }

    /// Deleting a route that does not exist is not an error.
    pub fn delete_route(&self, id: Uuid) -> Result<()> {
        self.conn
            .execute("DELETE FROM routes WHERE id = ?1", [id.to_string()])?;
        Ok(())
    }

    // Tracks.

    pub fn start_track(&self, name: &str) -> Result<Uuid> {
        let id = Uuid::new_v4();
        self.conn.execute(
            "INSERT INTO tracks (id, name, started, length_nm, points)
             VALUES (?1, ?2, ?3, 0.0, 0)",
            params![id.to_string(), name, format_time(&Utc::now())],
        )?;
        Ok(id)
    }

    /// Save a whole new track in one transaction: the row, its points and
    /// its length and count. An id that exists is refused (`InvalidInput`),
    /// never replaced. `now` is the start time of a track whose points have
    /// no times.
    pub fn save_track(&self, t: &Track, now: DateTime<Utc>) -> Result<()> {
        check_track_times(t).map_err(EngineError::InvalidInput)?;
        let key = t.id.to_string();
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let taken: bool = tx
            .query_row("SELECT 1 FROM tracks WHERE id = ?1", [&key], |_| Ok(true))
            .optional()?
            .unwrap_or(false);
        if taken {
            return Err(EngineError::InvalidInput("that track id is in use".into()));
        }
        let started = t.points.iter().find_map(|p| p.time).unwrap_or(now);
        let length_nm = track_length_nm(&t.points);
        tx.execute(
            "INSERT INTO tracks (id, name, started, length_nm, points)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                key,
                t.name,
                format_time(&started),
                length_nm,
                t.points.len() as i64
            ],
        )?;
        {
            let mut ins = tx.prepare_cached(
                "INSERT INTO track_points2 (track_id, lat, lon, time, segment)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for p in &t.points {
                ins.execute(params![
                    key,
                    p.pos.lat,
                    p.pos.lon,
                    p.time.as_ref().map(format_time),
                    p.segment
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Append one point and keep the track's length and count up to date,
    /// in one transaction. `NotFound` if the track does not exist. A track
    /// whose length is still NULL (made before schema v3) stays NULL: the
    /// backfill fills it.
    pub fn append_track_point(&self, id: Uuid, p: TrackPoint) -> Result<()> {
        // IMMEDIATE: the write lock is taken first, so the previous point
        // read here is the one the new point follows.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        append_point_in(&tx, id, &p, false)?;
        tx.commit()?;
        Ok(())
    }

    /// Write queued track ops, in order, in one IMMEDIATE transaction (all or
    /// none). A point for a track that does not exist is skipped; the id of
    /// such a track is returned once.
    pub(crate) fn apply_track_ops(&mut self, ops: &[TrackOp]) -> Result<Vec<Uuid>> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut gone = Vec::new();
        for op in ops {
            match op {
                TrackOp::Start { id, name, started } => {
                    tx.execute(
                        "INSERT OR IGNORE INTO tracks (id, name, started, length_nm, points)
                         VALUES (?1, ?2, ?3, 0.0, 0)",
                        params![id.to_string(), name, format_time(started)],
                    )?;
                    tx.execute(
                        "INSERT INTO settings (key, value) VALUES ('recording_track', ?1)
                         ON CONFLICT(key) DO UPDATE SET value = ?1",
                        [id.to_string()],
                    )?;
                }
                TrackOp::Stop => {
                    tx.execute("DELETE FROM settings WHERE key = 'recording_track'", [])?;
                }
                TrackOp::StopIf(id) => {
                    tx.execute(
                        "DELETE FROM settings WHERE key = 'recording_track' AND value = ?1",
                        [id.to_string()],
                    )?;
                }
                TrackOp::Resume(id) => {
                    let found: bool = tx.query_row(
                        "SELECT EXISTS (SELECT 1 FROM tracks
                         WHERE id = ?1 AND import_id IS NULL)",
                        [id.to_string()],
                        |r| r.get(0),
                    )?;
                    if found {
                        tx.execute(
                            "INSERT INTO settings (key, value) VALUES ('recording_track', ?1)
                             ON CONFLICT(key) DO UPDATE SET value = ?1",
                            [id.to_string()],
                        )?;
                    } else {
                        // What recorded before is not to go on either.
                        tx.execute("DELETE FROM settings WHERE key = 'recording_track'", [])?;
                        if !gone.contains(id) {
                            gone.push(*id);
                        }
                    }
                }
                TrackOp::Point { id, p } => match append_point_in(&tx, *id, p, true) {
                    Ok(()) => {}
                    Err(EngineError::NotFound) => {
                        if !gone.contains(id) {
                            gone.push(*id);
                        }
                    }
                    Err(e) => return Err(e),
                },
            }
        }
        tx.commit()?;
        Ok(gone)
    }

    pub fn get_track(&self, id: Uuid) -> Result<Track> {
        let key = id.to_string();
        let name: String = self
            .conn
            .query_row(
                "SELECT name FROM tracks WHERE id = ?1 AND import_id IS NULL",
                [&key],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(EngineError::NotFound)?;
        let mut points = Vec::new();
        // Old table first, then the new one (see `SCHEMA_V4`).
        for (table, segment) in [("track_points", "0"), ("track_points2", "segment")] {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT lat, lon, time, {segment} FROM {table} WHERE track_id = ?1 ORDER BY seq"
            ))?;
            let rows = stmt.query_map([&key], |r| {
                Ok((
                    r.get::<_, f64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, u32>(3)?,
                ))
            })?;
            for row in rows {
                let (lat, lon, time, segment) = row?;
                points.push(TrackPoint {
                    pos: LatLon { lat, lon },
                    time: time.as_deref().map(parse_time).transpose()?,
                    segment,
                });
            }
        }
        Ok(Track { id, name, points })
    }

    /// The newest `max` points of track `id`, oldest first; empty for a
    /// track that is not there. Reads only those rows.
    pub(crate) fn newest_track_points(&self, id: Uuid, max: usize) -> Result<Vec<TrackPoint>> {
        let key = id.to_string();
        let max = i64::try_from(max).unwrap_or(i64::MAX);
        let mut points: Vec<TrackPoint> = Vec::new();
        for table in TRACK_TABLES_NEWEST_FIRST {
            let left = max - points.len() as i64;
            if left <= 0 {
                break;
            }
            let mut stmt = self.conn.prepare(&format!(
                "SELECT lat, lon, time, {} FROM {table} WHERE track_id = ?1
                 ORDER BY seq DESC LIMIT ?2",
                segment_column(table)
            ))?;
            let rows = stmt.query_map(params![key, left], |r| {
                Ok((
                    r.get::<_, f64>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, u32>(3)?,
                ))
            })?;
            for row in rows {
                let (lat, lon, time, segment) = row?;
                points.push(TrackPoint {
                    pos: LatLon { lat, lon },
                    time: time.as_deref().map(parse_time).transpose()?,
                    segment,
                });
            }
        }
        points.reverse();
        Ok(points)
    }

    /// Give a track a new name. `NotFound` if there is no such track (a row
    /// of an unfinished import is not one).
    pub fn rename_track(&self, id: Uuid, name: &str) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE tracks SET name = ?2 WHERE id = ?1 AND import_id IS NULL",
            params![id.to_string(), name],
        )?;
        if n == 0 {
            return Err(EngineError::NotFound);
        }
        Ok(())
    }

    /// All tracks. A track whose length is not stored yet (made before
    /// schema v3) is worked out here and stored.
    pub fn list_tracks(&self) -> Result<Vec<TrackSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, started, length_nm, points FROM tracks
                 WHERE import_id IS NULL ORDER BY rowid",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut out = Vec::new();
        for (key, name, started, length, points) in rows {
            let (length_nm, points) = match (length, points) {
                (Some(l), Some(n)) => (l, n),
                _ => self.fill_track_stats(&key)?,
            };
            out.push(TrackSummary {
                id: parse_uuid(&key)?,
                name,
                started: parse_time(&started)?,
                ended: self.track_ended(&key)?,
                length_nm,
                points: points.max(0) as usize,
            });
        }
        Ok(out)
    }

    /// One page of tracks (oldest first) and how many there are. Only the
    /// stored length and count are used: a track without them (made before
    /// schema v3) shows zeros here until the list has worked them out.
    /// One page of tracks, without `exclude` (and not counting it).
    pub fn list_tracks_page(
        &self,
        offset: usize,
        limit: usize,
        exclude: Option<Uuid>,
    ) -> Result<(Vec<TrackSummary>, usize)> {
        let skip = exclude.map(|u| u.to_string());
        let total: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE import_id IS NULL
             AND (?1 IS NULL OR id <> ?1)",
            [&skip],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT id, name, started, length_nm, points FROM tracks
             WHERE import_id IS NULL AND (?3 IS NULL OR id <> ?3)
             ORDER BY rowid LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt
            .query_map(params![limit as i64, offset as i64, skip], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<f64>>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        drop(stmt);
        let mut out = Vec::new();
        for (key, name, started, length, points) in rows {
            out.push(TrackSummary {
                id: parse_uuid(&key)?,
                name,
                started: parse_time(&started)?,
                ended: self.track_ended(&key)?,
                length_nm: length.unwrap_or(0.0),
                points: points.unwrap_or(0).max(0) as usize,
            });
        }
        Ok((out, usize::try_from(total).unwrap_or(0)))
    }

    /// A track's name and at most `max_points` of its points between the
    /// two times (both ends of the range kept, the rest evenly spread), as
    /// `(utc_ms, position)`; a point without a time has 0. Rows are read one
    /// at a time and only the kept ones are held, so a track of a million
    /// points costs time, not memory. `None` if there is no such track.
    pub fn track_thinned(
        &self,
        id: Uuid,
        from_utc_ms: Option<i64>,
        to_utc_ms: Option<i64>,
        max_points: usize,
    ) -> Result<Option<ThinnedTrack>> {
        let key = id.to_string();
        let Some(name) = self
            .conn
            .query_row(
                "SELECT name FROM tracks WHERE id = ?1 AND import_id IS NULL",
                [&key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let max_points = max_points.max(1);
        let in_range =
            |ms: i64| from_utc_ms.is_none_or(|f| ms >= f) && to_utc_ms.is_none_or(|t| ms <= t);
        let row_ms = |time: Option<String>| -> Result<i64> {
            Ok(time
                .as_deref()
                .map(parse_time)
                .transpose()?
                .map_or(0, |t| t.timestamp_millis()))
        };
        // Pass 1: how many points are in range.
        let mut count = 0usize;
        for table in ["track_points", "track_points2"] {
            if from_utc_ms.is_none() && to_utc_ms.is_none() {
                let n: i64 = self.conn.query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE track_id = ?1"),
                    [&key],
                    |r| r.get(0),
                )?;
                count += usize::try_from(n).unwrap_or(0);
                continue;
            }
            let mut stmt = self.conn.prepare(&format!(
                "SELECT time FROM {table} WHERE track_id = ?1 ORDER BY seq"
            ))?;
            let mut rows = stmt.query([&key])?;
            let mut n = 0usize;
            while let Some(r) = rows.next()? {
                n += 1;
                if n.is_multiple_of(256) {
                    self.budget.check()?;
                }
                if in_range(row_ms(r.get::<_, Option<String>>(0)?)?) {
                    count += 1;
                }
            }
        }
        // Pass 2: keep point `i * (count - 1) / (max - 1)` of the range.
        let keep = max_points.min(count);
        let mut wanted = (0..keep).map(|i| {
            if keep == 1 {
                0
            } else {
                i * (count - 1) / (keep - 1)
            }
        });
        let mut next_wanted = wanted.next();
        let mut out = Vec::with_capacity(keep);
        let mut index = 0usize;
        'tables: for table in ["track_points", "track_points2"] {
            if next_wanted.is_none() {
                break;
            }
            let mut stmt = self.conn.prepare(&format!(
                "SELECT lat, lon, time FROM {table} WHERE track_id = ?1 ORDER BY seq"
            ))?;
            let mut rows = stmt.query([&key])?;
            let mut n = 0usize;
            while let Some(r) = rows.next()? {
                n += 1;
                if n.is_multiple_of(256) {
                    self.budget.check()?;
                }
                let ms = row_ms(r.get::<_, Option<String>>(2)?)?;
                if !in_range(ms) {
                    continue;
                }
                // Several wanted indexes can fall on one point (a short
                // range): keep each point once.
                let mut took = false;
                while next_wanted == Some(index) {
                    if !took {
                        out.push((
                            ms,
                            LatLon {
                                lat: r.get(0)?,
                                lon: r.get(1)?,
                            },
                        ));
                        took = true;
                    }
                    next_wanted = wanted.next();
                }
                index += 1;
                if next_wanted.is_none() {
                    break 'tables;
                }
            }
        }
        Ok(Some(ThinnedTrack { name, points: out }))
    }

    /// Time of the last point that has a time. New points come after old
    /// ones, so look in `track_points2` first, then `track_points`. One
    /// indexed lookup each (`(track_id, seq)`); points without a time are walked
    /// back past, to the start of the track if none has one.
    fn track_ended(&self, key: &str) -> Result<Option<DateTime<Utc>>> {
        for table in TRACK_TABLES_NEWEST_FIRST {
            let t: Option<String> = self
                .conn
                .query_row(
                    &format!(
                        "SELECT time FROM {table}
                         WHERE track_id = ?1 AND time IS NOT NULL
                         ORDER BY seq DESC LIMIT 1"
                    ),
                    [key],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(t) = t {
                return Ok(Some(parse_time(&t)?));
            }
        }
        Ok(None)
    }

    /// Length, count and last point of a track's points after `after_seq`,
    /// continuing a path that ends at `prev`. Reads only; no timestamps.
    fn walk_track(
        &self,
        table: &str,
        key: &str,
        after_seq: i64,
        mut prev: Option<(LatLon, u32)>,
    ) -> Result<TrackWalk> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT seq, lat, lon, {} FROM {table}
             WHERE track_id = ?1 AND seq > ?2 ORDER BY seq",
            segment_column(table)
        ))?;
        let rows = stmt.query_map(params![key, after_seq], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                LatLon {
                    lat: r.get(1)?,
                    lon: r.get(2)?,
                },
                r.get::<_, u32>(3)?,
            ))
        })?;
        let mut w = TrackWalk {
            length_nm: 0.0,
            count: 0,
            last_seq: after_seq,
            last: prev,
        };
        for row in rows {
            let (seq, p, segment) = row?;
            if let Some((q, s)) = prev
                && s == segment
            {
                w.length_nm += distance_nm(q, p);
            }
            prev = Some((p, segment));
            w.count += 1;
            w.last_seq = seq;
            w.last = prev;
        }
        Ok(w)
    }

    /// Work out a track's length and count and store them (only where
    /// still NULL). The long walk is a plain read, so appends are not held
    /// up; the write lock is taken only to add any points that arrived
    /// during the walk and to store the result.
    fn fill_track_stats(&self, key: &str) -> Result<(f64, i64)> {
        // Old points first, then the new table's, as a track is read.
        let old = self.walk_track("track_points", key, 0, None)?;
        let first = self.walk_track("track_points2", key, 0, old.last)?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        // Only the new table still takes points.
        let tail = self.walk_track("track_points2", key, first.last_seq, first.last)?;
        let length_nm = old.length_nm + first.length_nm + tail.length_nm;
        let count = old.count + first.count + tail.count;
        let n = tx.execute(
            "UPDATE tracks SET length_nm = ?2, points = ?3
             WHERE id = ?1 AND (length_nm IS NULL OR points IS NULL)",
            params![key, length_nm, count],
        )?;
        if n == 0 {
            // Filled meanwhile (an append cannot fill a NULL one): use it.
            let stored = tx
                .query_row(
                    "SELECT length_nm, points FROM tracks WHERE id = ?1",
                    [key],
                    |r| Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, Option<i64>>(1)?)),
                )
                .optional()?;
            tx.commit()?;
            return Ok(match stored {
                Some((Some(l), Some(c))) => (l, c),
                _ => (length_nm, count),
            });
        }
        tx.commit()?;
        Ok((length_nm, count))
    }

    /// Fill the length and count of up to `max_tracks` tracks that have
    /// none (made before schema v3). Returns how many were filled; 0 means
    /// none are left.
    pub fn backfill_track_lengths(&self, max_tracks: usize) -> Result<usize> {
        let keys: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM tracks WHERE (length_nm IS NULL OR points IS NULL)
                 AND import_id IS NULL LIMIT ?1",
            )?;
            stmt.query_map([max_tracks as i64], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?
        };
        for key in &keys {
            self.fill_track_stats(key)?;
        }
        Ok(keys.len())
    }

    /// Delete a track in chunks, so the write lock is never held for long
    /// (a cascade delete of millions of points would make writers on the
    /// other connection, such as the anchor save, time out). The track's
    /// stored length and count are set to NULL first, so a delete cut short
    /// by a crash leaves a track the backfill recomputes. Deleting a track
    /// that does not exist is not an error.
    pub fn delete_track(&self, id: Uuid) -> Result<()> {
        self.delete_track_with(id, DELETE_CHUNK, DELETE_YIELD, None)
    }

    /// `delete_track` with its chunk size and pause. `stop_after`: stop
    /// after that many chunks, as a crash would (tests).
    pub(crate) fn delete_track_with(
        &self,
        id: Uuid,
        chunk: usize,
        pause: std::time::Duration,
        stop_after: Option<usize>,
    ) -> Result<()> {
        self.delete_track_begin(id)?;
        let mut done = 0;
        let mut batch = Batcher::new(chunk);
        loop {
            if stop_after.is_some_and(|n| done >= n) {
                return Ok(());
            }
            let t = std::time::Instant::now();
            let n = self.delete_track_chunk(id, batch.size())?;
            batch.observe(t.elapsed());
            done += 1;
            if n == 0 {
                break;
            }
            std::thread::sleep(pause);
        }
        self.delete_track_finish(id)
    }

    /// Step 1 of a chunked track delete: the track's stored length and count
    /// are set to NULL, so a delete cut short by a crash leaves a track the
    /// backfill recomputes.
    pub(crate) fn delete_track_begin(&self, id: Uuid) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE tracks SET points = NULL, length_nm = NULL WHERE id = ?1",
            [id.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Step 2: delete up to `chunk` points of the track in one transaction
    /// (newest table first). Returns how many were deleted; 0 means none are
    /// left.
    pub(crate) fn delete_track_chunk(&self, id: Uuid, chunk: usize) -> Result<usize> {
        let key = id.to_string();
        for table in TRACK_TABLES_NEWEST_FIRST {
            let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
            let n = tx.execute(
                &format!(
                    "DELETE FROM {table} WHERE seq IN
                     (SELECT seq FROM {table} WHERE track_id = ?1 LIMIT ?2)"
                ),
                params![key, chunk as i64],
            )?;
            slow_rows(n);
            tx.commit()?;
            if n > 0 {
                return Ok(n);
            }
        }
        Ok(0)
    }

    /// Step 3: remove the (now empty) track row.
    pub(crate) fn delete_track_finish(&self, id: Uuid) -> Result<()> {
        self.conn
            .execute("DELETE FROM tracks WHERE id = ?1", [id.to_string()])?;
        Ok(())
    }

    /// The import ids of rows still hidden (parent tables only, so it is quick).
    pub fn unfinished_import_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT import_id FROM tracks WHERE import_id IS NOT NULL
             UNION SELECT import_id FROM routes WHERE import_id IS NOT NULL
             UNION SELECT import_id FROM waypoints WHERE import_id IS NOT NULL",
        )?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Delete rows of imports that never finished (`import_id` still set),
    /// at most `chunk` rows in one transaction, so the write lock is never
    /// held long. Order: the points (`track_points2`, then `track_points`),
    /// the points of hidden routes, then the parent rows. Returns the rows
    /// deleted; 0 means nothing is left. Call it until it returns 0.
    /// Only rows of the given `ids` are touched (see `unfinished_import_ids`),
    /// so an import that started after the ids were read is safe.
    pub fn delete_unfinished_imports(&self, chunk: usize, ids: &[String]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        let mut budget = chunk;
        // ?1 is the budget; ?2.. are the import ids. Only these ids are
        // touched, so an import that started after they were read is safe.
        let marks = (0..ids.len())
            .map(|i| format!("?{}", i + 2))
            .collect::<Vec<_>>()
            .join(",");
        let hidden = |table: &str| format!("SELECT id FROM {table} WHERE import_id IN ({marks})");
        let steps: [(&str, String); 6] = [
            (
                "track_points2",
                format!(
                    "seq IN (SELECT seq FROM track_points2 WHERE track_id IN ({}) LIMIT ?1)",
                    hidden("tracks")
                ),
            ),
            (
                "track_points",
                format!(
                    "seq IN (SELECT seq FROM track_points WHERE track_id IN ({}) LIMIT ?1)",
                    hidden("tracks")
                ),
            ),
            (
                "route_points",
                format!(
                    "rowid IN (SELECT rowid FROM route_points WHERE route_id IN ({}) LIMIT ?1)",
                    hidden("routes")
                ),
            ),
            (
                "tracks",
                format!(
                    "rowid IN (SELECT rowid FROM tracks WHERE import_id IN ({marks}) LIMIT ?1)"
                ),
            ),
            (
                "routes",
                format!(
                    "rowid IN (SELECT rowid FROM routes WHERE import_id IN ({marks}) LIMIT ?1)"
                ),
            ),
            (
                "waypoints",
                format!(
                    "rowid IN (SELECT rowid FROM waypoints WHERE import_id IN ({marks}) LIMIT ?1)"
                ),
            ),
        ];
        // A step that used up the whole budget leaves none for the next, so
        // parents go only after all their points are gone.
        for (table, filter) in &steps {
            if budget == 0 {
                break;
            }
            let mut args: Vec<rusqlite::types::Value> = vec![(budget as i64).into()];
            args.extend(ids.iter().map(|i| i.clone().into()));
            let n = tx.execute(
                &format!("DELETE FROM {table} WHERE {filter}"),
                rusqlite::params_from_iter(args),
            )?;
            budget -= n;
        }
        slow_rows(chunk - budget);
        tx.commit()?;
        Ok(chunk - budget)
    }

    // Settings.

    /// `PRAGMA user_version`: 4 is the tables, 5 is "safety keys moved out".
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    /// Every settings row whose key lives in the safety store.
    pub(crate) fn safety_keys(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM settings ORDER BY key")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (k, v) = row?;
            if is_safety_key(&k) {
                out.push((k, v));
            }
        }
        Ok(out)
    }

    /// The id of the safety store this file is paired with, if any.
    pub(crate) fn safety_store_id(&self) -> Result<Option<Uuid>> {
        self.get_setting(SAFETY_STORE_ID_SETTING)?
            .map(|s| parse_uuid(&s))
            .transpose()
    }

    /// Delete every safety key, pair with `store_id` and set the version to
    /// 5, in one IMMEDIATE transaction. Safe to repeat.
    pub(crate) fn finish_safety_split(&mut self, store_id: Uuid) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let keys: Vec<String> = {
            let mut stmt = tx.prepare("SELECT key FROM settings")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut keys = Vec::new();
            for row in rows {
                let k = row?;
                if is_safety_key(&k) {
                    keys.push(k);
                }
            }
            keys
        };
        for k in keys {
            tx.execute("DELETE FROM settings WHERE key = ?1", [k])?;
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![SAFETY_STORE_ID_SETTING, store_id.to_string()],
        )?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.check_setting_writes()?;
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    /// Save `off` as the switched-off charts and delete the old folder
    /// order, chart group, automatic groups switch and hidden charts, in one
    /// IMMEDIATE transaction: all or none. The hand-made groups stay.
    pub fn tidy_charts(&self, off: &[PathBuf], keep_hidden: bool) -> Result<()> {
        self.check_setting_writes()?;
        let json = serde_json::to_string(off).map_err(|e| EngineError::Store(e.to_string()))?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES ('charts_off', ?1)
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            params![json],
        )?;
        tx.execute(
            "DELETE FROM settings WHERE key IN
             ('chart_folder_order', 'chart_group_active', 'chart_groups_auto')
             OR (key = 'hidden_charts' AND NOT ?1)",
            params![keep_hidden],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Save all `marks` (insert or update by id) in one IMMEDIATE
    /// transaction: all or none. A repeat is harmless. The engine calls this
    /// with `core` released, then deletes the `mob` key in the safety
    /// store. A locked file fails after the usual 5 s wait.
    pub fn save_waypoints(&mut self, marks: &[Waypoint]) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for m in marks {
            upsert_waypoint(&tx, m)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Test hook: while on, saving or deleting any setting fails.
    #[doc(hidden)]
    pub fn fail_store_writes(&self, on: bool) {
        self.fail_setting_writes.set(on);
    }

    fn check_setting_writes(&self) -> Result<()> {
        if self.fail_setting_writes.get() {
            return Err(EngineError::Store("writes switched off for a test".into()));
        }
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<()> {
        self.check_setting_writes()?;
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use dhruva_core::LatLon;

    fn wp(name: &str, lat: f64, lon: f64) -> Waypoint {
        Waypoint {
            id: Uuid::new_v4(),
            name: name.into(),
            pos: LatLon { lat, lon },
            sym: None,
            note: None,
            created: None,
            eta: None,
        }
    }

    fn open() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("dhruva.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn waypoint_save_list_delete() {
        let (_d, s) = open();
        let a = wp("Anchorage", 12.5, 80.1);
        let b = wp("Buoy", 12.6, 80.2);
        s.save_waypoint(&a).unwrap();
        s.save_waypoint(&b).unwrap();
        let mut got = s.list_waypoints().unwrap();
        got.sort_by(|x, y| x.name.cmp(&y.name));
        assert_eq!(got, vec![a.clone(), b.clone()]);
        // Saving again with the same id updates in place.
        let a2 = Waypoint {
            name: "Anchorage 2".into(),
            ..a.clone()
        };
        s.save_waypoint(&a2).unwrap();
        assert_eq!(s.list_waypoints().unwrap().len(), 2);
        s.delete_waypoint(a.id).unwrap();
        assert_eq!(s.list_waypoints().unwrap(), vec![b]);
    }

    #[test]
    fn route_round_trip_keeps_point_order() {
        let (_d, mut s) = open();
        let r = Route {
            id: Uuid::new_v4(),
            name: "Home".into(),
            // Deliberately not sorted by name, lat or lon.
            points: vec![
                wp("C", 10.0, 80.0),
                wp("A", 11.0, 79.0),
                wp("B", 9.0, 81.0),
                wp("A", 11.0, 79.0),
            ],
        };
        s.save_route(&r).unwrap();
        assert_eq!(s.get_route(r.id).unwrap(), r);
        // Re-saving a shorter route replaces the old points.
        let r2 = Route {
            points: vec![r.points[2].clone(), r.points[0].clone()],
            ..r.clone()
        };
        s.save_route(&r2).unwrap();
        assert_eq!(s.get_route(r.id).unwrap(), r2);
    }

    #[test]
    fn list_routes_reports_length() {
        let (_d, mut s) = open();
        let r = Route {
            id: Uuid::new_v4(),
            name: "Equator".into(),
            points: vec![wp("W", 0.0, 0.0), wp("E", 0.0, 1.0)],
        };
        s.save_route(&r).unwrap();
        let list = s.list_routes().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, r.id);
        assert_eq!(list[0].name, "Equator");
        assert_eq!(list[0].points, 2);
        assert!(
            (list[0].length_nm - 60.04).abs() < 0.01,
            "{}",
            list[0].length_nm
        );
    }

    #[test]
    fn delete_route_then_get_is_not_found() {
        let (_d, mut s) = open();
        let r = Route {
            id: Uuid::new_v4(),
            name: "Gone".into(),
            points: vec![wp("A", 1.0, 1.0)],
        };
        s.save_route(&r).unwrap();
        s.delete_route(r.id).unwrap();
        assert!(matches!(s.get_route(r.id), Err(EngineError::NotFound)));
        assert!(s.list_routes().unwrap().is_empty());
        // Route points are not left behind as stand-alone waypoints.
        assert!(s.list_waypoints().unwrap().is_empty());
        assert!(matches!(
            s.get_route(Uuid::new_v4()),
            Err(EngineError::NotFound)
        ));
    }

    #[test]
    fn track_points_append_and_read_back_in_order() {
        let (_d, s) = open();
        let id = s.start_track("Morning").unwrap();
        // Times are deliberately not increasing: order is append order.
        let times = [50, 10, 30];
        let pts: Vec<TrackPoint> = times
            .iter()
            .enumerate()
            .map(|(i, t)| TrackPoint {
                pos: LatLon {
                    lat: i as f64 * 0.001,
                    lon: 80.0,
                },
                time: Some(Utc.timestamp_opt(1_700_000_000 + t, 123_000_000).unwrap()),
                segment: 0,
            })
            .collect();
        for p in &pts {
            s.append_track_point(id, p.clone()).unwrap();
        }
        let t = s.get_track(id).unwrap();
        assert_eq!(t.id, id);
        assert_eq!(t.name, "Morning");
        assert_eq!(t.points, pts);

        let list = s.list_tracks().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);
        assert!((list[0].length_nm - 0.002 * 60.04).abs() < 0.01);

        assert!(matches!(
            s.append_track_point(Uuid::new_v4(), pts[0].clone()),
            Err(EngineError::NotFound)
        ));
        s.delete_track(id).unwrap();
        assert!(matches!(s.get_track(id), Err(EngineError::NotFound)));
        assert!(s.list_tracks().unwrap().is_empty());
    }

    fn track_pts(n: usize) -> Vec<TrackPoint> {
        (0..n)
            .map(|i| TrackPoint {
                pos: LatLon {
                    lat: i as f64 / 60.0,
                    lon: 80.0,
                },
                time: Some(Utc.timestamp_opt(1_700_000_000 + i as i64, 0).unwrap()),
                segment: 0,
            })
            .collect()
    }

    #[test]
    fn migration_from_v2_adds_columns_and_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v2.db");
        let w = wp("Old", 1.0, 2.0);
        let track = Uuid::new_v4();
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(SCHEMA_V1).unwrap();
            c.execute_batch(SCHEMA_V2).unwrap();
            c.execute(
                "INSERT INTO waypoints (id, name, lat, lon) VALUES (?1, ?2, 1.0, 2.0)",
                params![w.id.to_string(), w.name],
            )
            .unwrap();
            c.execute(
                "INSERT INTO tracks (id, name, started) VALUES (?1, 'Old', ?2)",
                params![track.to_string(), format_time(&Utc::now())],
            )
            .unwrap();
            for p in track_pts(3) {
                c.execute(
                    "INSERT INTO track_points (track_id, lat, lon, time) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        track.to_string(),
                        p.pos.lat,
                        p.pos.lon,
                        format_time(&p.time.unwrap())
                    ],
                )
                .unwrap();
            }
            c.pragma_update(None, "user_version", 2).unwrap();
        }
        let s = Store::open(&path).unwrap();
        let ver: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 4);
        let got = s.list_waypoints().unwrap();
        assert_eq!(got, vec![w]);
        assert_eq!(got[0].sym, None);
        // The old track has no stored length: it is worked out when listed.
        let list = s.list_tracks().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].points, 3);
        // The end comes from the old table's last point.
        assert_eq!(list[0].ended, track_pts(3).last().unwrap().time);
        assert!(
            (list[0].length_nm - 2.0).abs() < 0.01,
            "{}",
            list[0].length_nm
        );
        // ... and stored.
        let (len, n): (f64, i64) = s
            .conn
            .query_row("SELECT length_nm, points FROM tracks", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert!((len - 2.0).abs() < 0.01);
        assert_eq!(n, 3);
    }

    #[test]
    fn waypoint_sym_note_created_round_trip() {
        let (_d, s) = open();
        let mut w = wp("MOB 12:00", 12.5, 80.1);
        w.sym = Some("mob".into());
        w.note = Some("Fell off the port side".into());
        w.created = Some(Utc.timestamp_opt(1_700_000_000, 123_456_789).unwrap());
        s.save_waypoint(&w).unwrap();
        assert_eq!(s.list_waypoints().unwrap(), vec![w.clone()]);
        // Updating with the fields cleared clears them.
        let plain = Waypoint {
            sym: None,
            note: None,
            created: None,
            eta: None,
            ..w
        };
        s.save_waypoint(&plain).unwrap();
        assert_eq!(s.list_waypoints().unwrap(), vec![plain]);
    }

    #[test]
    fn append_keeps_length_and_count() {
        let (_d, s) = open();
        let id = s.start_track("T").unwrap();
        let (len, n): (f64, i64) = s
            .conn
            .query_row("SELECT length_nm, points FROM tracks", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((len, n), (0.0, 0));
        for p in track_pts(3) {
            s.append_track_point(id, p).unwrap();
        }
        let (len, n): (f64, i64) = s
            .conn
            .query_row("SELECT length_nm, points FROM tracks", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert!((len - 2.0).abs() < 0.01, "{len}");
        assert_eq!(n, 3);
        let list = s.list_tracks().unwrap();
        assert_eq!(list[0].points, 3);
        // A point for a track that is gone changes nothing.
        assert!(matches!(
            s.append_track_point(Uuid::new_v4(), track_pts(1).remove(0)),
            Err(EngineError::NotFound)
        ));
    }

    #[test]
    fn append_to_an_unfilled_track_leaves_it_for_the_backfill() {
        let (_d, s) = open();
        let id = s.start_track("Old").unwrap();
        for p in track_pts(3) {
            s.append_track_point(id, p).unwrap();
        }
        s.conn
            .execute("UPDATE tracks SET length_nm = NULL, points = NULL", [])
            .unwrap();
        s.append_track_point(id, track_pts(5).remove(4)).unwrap();
        let (len, n): (Option<f64>, Option<i64>) = s
            .conn
            .query_row("SELECT length_nm, points FROM tracks", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((len, n), (None, None));
        assert_eq!(s.backfill_track_lengths(10).unwrap(), 1);
        let list = s.list_tracks().unwrap();
        assert_eq!(list[0].points, 4);
        assert!(list[0].length_nm > 3.9);
        assert_eq!(s.backfill_track_lengths(10).unwrap(), 0);
    }

    #[test]
    fn backfill_fills_in_batches() {
        let (_d, s) = open();
        for _ in 0..3 {
            let id = s.start_track("T").unwrap();
            for p in track_pts(2) {
                s.append_track_point(id, p).unwrap();
            }
        }
        s.conn
            .execute("UPDATE tracks SET length_nm = NULL, points = NULL", [])
            .unwrap();
        assert_eq!(s.backfill_track_lengths(2).unwrap(), 2);
        assert_eq!(s.backfill_track_lengths(2).unwrap(), 1);
        assert_eq!(s.backfill_track_lengths(2).unwrap(), 0);
        let nulls: i64 = s
            .conn
            .query_row(
                "SELECT COUNT(*) FROM tracks WHERE length_nm IS NULL OR points IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(nulls, 0);
    }

    fn lock_from_another_connection(path: &Path) -> rusqlite::Connection {
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch("BEGIN IMMEDIATE").unwrap();
        c
    }

    #[test]
    fn save_waypoints_is_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dhruva.db");
        let mut s = Store::open(&path).unwrap();
        let marks = [wp("MOB", 1.0, 2.0), wp("Pos 2", 1.1, 2.1)];

        // Another connection holds the write lock: nothing is written.
        let other = lock_from_another_connection(&path);
        assert!(s.save_waypoints(&marks).is_err());
        other.execute_batch("ROLLBACK").unwrap();
        assert!(s.list_waypoints().unwrap().is_empty());

        // A failure part way (the second mark is refused) rolls the first back.
        s.conn
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON waypoints WHEN NEW.name = 'Pos 2'
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        assert!(s.save_waypoints(&marks).is_err());
        assert!(s.list_waypoints().unwrap().is_empty());
        s.conn.execute_batch("DROP TRIGGER refuse").unwrap();

        // Without trouble both marks are in.
        s.save_waypoints(&marks).unwrap();
        assert_eq!(s.list_waypoints().unwrap().len(), 2);
        // Again: upsert by id, still two.
        s.save_waypoints(&marks).unwrap();
        assert_eq!(s.list_waypoints().unwrap().len(), 2);
    }

    #[test]
    fn apply_track_ops_writes_in_order_and_reports_a_deleted_track() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("dhruva.db")).unwrap();
        let id = Uuid::new_v4();
        let gone = Uuid::new_v4();
        let pt = |lat: f64| TrackPoint {
            pos: LatLon { lat, lon: 2.0 },
            time: Some(Utc::now()),
            segment: 0,
        };
        let ops = vec![
            TrackOp::Start {
                id,
                name: "T".into(),
                started: Utc::now(),
            },
            TrackOp::Point { id, p: pt(1.0) },
            TrackOp::Point {
                id: gone,
                p: pt(5.0),
            },
            TrackOp::Point { id, p: pt(1.5) },
            TrackOp::Point {
                id: gone,
                p: pt(5.5),
            },
        ];
        assert_eq!(s.apply_track_ops(&ops).unwrap(), vec![gone]);
        let t = s.get_track(id).unwrap();
        assert_eq!(t.points.len(), 2);
        assert!(t.points[0].pos.lat < t.points[1].pos.lat);
        assert_eq!(s.list_tracks().unwrap()[0].points, 2);
        assert_eq!(
            s.get_setting("recording_track").unwrap(),
            Some(id.to_string())
        );
        // A start again is harmless; a stop clears the setting.
        s.apply_track_ops(&[ops[0].clone(), TrackOp::Stop]).unwrap();
        assert_eq!(s.list_tracks().unwrap().len(), 1);
        assert_eq!(s.get_setting("recording_track").unwrap(), None);
    }

    #[test]
    fn resume_takes_only_a_track_that_exists() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("d.sqlite")).unwrap();
        let a = s.start_track("a").unwrap();
        s.apply_track_ops(&[TrackOp::Stop]).unwrap();
        assert!(s.apply_track_ops(&[TrackOp::Resume(a)]).unwrap().is_empty());
        let gone = Uuid::new_v4();
        assert_eq!(
            s.apply_track_ops(&[TrackOp::Resume(gone)]).unwrap(),
            vec![gone]
        );
        let rec = s.get_setting("recording_track").unwrap();
        assert_eq!(rec, None, "what recorded before does not go on");
        assert_eq!(s.list_tracks().unwrap().len(), 1, "no row made");
    }

    #[test]
    fn stop_if_clears_the_recording_only_for_that_track() {
        let (_d, mut s) = open();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let start = |id| TrackOp::Start {
            id,
            name: "T".into(),
            started: Utc::now(),
        };
        s.apply_track_ops(&[start(a), start(b), TrackOp::StopIf(a)])
            .unwrap();
        assert_eq!(
            s.get_setting("recording_track").unwrap(),
            Some(b.to_string())
        );
        s.apply_track_ops(&[TrackOp::StopIf(b)]).unwrap();
        assert_eq!(s.get_setting("recording_track").unwrap(), None);
    }

    #[test]
    fn interrupted_track_delete_leaves_null_stats_for_the_backfill() {
        let (_d, s) = open();
        let id = s.start_track("big").unwrap();
        for p in track_pts(5) {
            s.append_track_point(id, p).unwrap();
        }
        let none = std::time::Duration::ZERO;
        // Chunks of 2, stopped after one: 3 points are left.
        s.delete_track_with(id, 2, none, Some(1)).unwrap();
        let (len, n): (Option<f64>, Option<i64>) = s
            .conn
            .query_row("SELECT length_nm, points FROM tracks", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((len, n), (None, None));
        assert_eq!(s.backfill_track_lengths(10).unwrap(), 1);
        let list = s.list_tracks().unwrap();
        assert_eq!(list[0].points, 3);
        // Finishing the delete removes the rest and the track.
        s.delete_track_with(id, 2, none, None).unwrap();
        assert!(s.list_tracks().unwrap().is_empty());
        let left: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM track_points", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
        // Deleting a track that is not there is fine.
        s.delete_track(id).unwrap();
    }

    #[test]
    fn settings_persist_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dhruva.db");
        {
            let s = Store::open(&path).unwrap();
            assert_eq!(s.get_setting("anchor").unwrap(), None);
            s.set_setting("anchor", "one").unwrap();
            s.set_setting("anchor", "two").unwrap();
            s.set_setting("other", "x").unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.get_setting("anchor").unwrap().as_deref(), Some("two"));
        s.delete_setting("anchor").unwrap();
        assert_eq!(s.get_setting("anchor").unwrap(), None);
        assert_eq!(s.get_setting("other").unwrap().as_deref(), Some("x"));
    }

    #[test]
    fn open_sets_wal_and_schema_version() {
        let (_d, s) = open();
        drop(s);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.db");
        drop(Store::open(&path).unwrap());
        let c = rusqlite::Connection::open(&path).unwrap();
        let mode: String = c
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        let ver: i64 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(ver, 4);
    }

    #[test]
    fn migration_from_v1_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v1.db");
        let w = wp("Old", 1.0, 2.0);
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(SCHEMA_V1).unwrap();
            c.execute(
                "INSERT INTO waypoints (id, name, lat, lon) VALUES (?1, ?2, 1.0, 2.0)",
                params![w.id.to_string(), w.name],
            )
            .unwrap();
            c.pragma_update(None, "user_version", 1).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.list_waypoints().unwrap(), vec![w]);
        assert!(s.list_chart_groups().unwrap().is_empty());
        let ver: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 4);
    }

    #[test]
    fn open_sets_synchronous_full() {
        let (_d, s) = open();
        let v: i64 = s
            .conn
            .query_row("PRAGMA synchronous", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 2, "2 = FULL");
    }

    /// SQLite's own auto-checkpoint would run inside a commit, under
    /// whatever engine lock the writer holds (issue #43). Every connection
    /// the engine opens turns it off; the checkpoint thread does it.
    #[test]
    fn engine_connections_never_checkpoint_in_a_commit() {
        let (d, s) = open();
        let auto = |c: &Connection| -> i64 {
            c.query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(auto(&s.conn), 0, "open");
        let p = d.path().join("dhruva.db");
        let other = Store::open_existing(&p, std::time::Duration::from_millis(100)).unwrap();
        assert_eq!(auto(&other.conn), 0, "open_existing");
    }

    #[test]
    fn version_6_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.db");
        drop(Store::open(&path).unwrap());
        let c = rusqlite::Connection::open(&path).unwrap();
        c.pragma_update(None, "user_version", 6).unwrap();
        drop(c);
        assert!(matches!(Store::open(&path), Err(EngineError::Store(_))));
    }

    #[test]
    fn version_5_opens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.db");
        drop(Store::open(&path).unwrap());
        let c = rusqlite::Connection::open(&path).unwrap();
        c.pragma_update(None, "user_version", 5).unwrap();
        drop(c);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 5);
    }

    // Route points with a note and an ETA (route drafts).

    #[test]
    fn route_points_keep_note_and_eta() {
        let (_d, mut s) = open();
        let mut a = wp("Start", 40.0, -20.0);
        let mut b = wp("Horta", 38.5, -28.6);
        a.eta = Some(Utc.timestamp_millis_opt(1_800_000_000_000).unwrap());
        b.note = Some("Horta, stop 12 h, leave Wed 07:00".into());
        b.eta = Some(Utc.timestamp_millis_opt(1_800_086_400_123).unwrap());
        let r = Route {
            id: Uuid::new_v4(),
            name: "Trip".into(),
            points: vec![a, wp("via", 39.0, -25.0), b],
        };
        s.save_route(&r).unwrap();
        assert_eq!(s.get_route(r.id).unwrap(), r);
        // Saving again replaces the points and their details; none are left
        // over for a point that no longer has them.
        let mut r2 = r.clone();
        r2.points[2].note = None;
        r2.points[2].eta = None;
        r2.points.remove(0);
        s.save_route(&r2).unwrap();
        assert_eq!(s.get_route(r.id).unwrap(), r2);
        // The route list does not need the details.
        assert_eq!(s.list_routes().unwrap()[0].points, 2);
    }

    /// A file from before route points had a note and an ETA: the table has
    /// no such columns. It opens, the route loads with no note and no ETA,
    /// the same file is still version 4, and a new save works.
    #[test]
    fn old_route_without_note_and_eta_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        let route = Uuid::new_v4();
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(SCHEMA_V1).unwrap();
            c.execute_batch(SCHEMA_V2).unwrap();
            c.execute_batch(SCHEMA_V3).unwrap();
            c.execute_batch(SCHEMA_V4).unwrap();
            c.execute(
                "INSERT INTO routes (id, name) VALUES (?1, 'Old')",
                [route.to_string()],
            )
            .unwrap();
            for (i, lat) in [10.0, 11.0].into_iter().enumerate() {
                c.execute(
                    "INSERT INTO route_points (route_id, idx, wp_id, name, lat, lon)
                     VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                    params![
                        route.to_string(),
                        i as i64,
                        Uuid::new_v4().to_string(),
                        format!("P{i}"),
                        lat
                    ],
                )
                .unwrap();
            }
            c.pragma_update(None, "user_version", 4).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 4, "the version is not moved");
        let r = s.get_route(route).unwrap();
        assert_eq!(r.points.len(), 2);
        assert!(r.points.iter().all(|p| p.note.is_none() && p.eta.is_none()));
        assert_eq!(r.points[1].name, "P1");
        // A second open does not trip over the columns it added.
        drop(s);
        let mut s = Store::open(&path).unwrap();
        let mut r = s.get_route(route).unwrap();
        r.points[0].note = Some("n".into());
        s.save_route(&r).unwrap();
        assert_eq!(s.get_route(route).unwrap(), r);
    }

    #[test]
    fn migrate_never_writes_5() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.db");
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 4);
        drop(s);
        // Reopening a version 4 file leaves it at 4, too.
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 4);
        // And an old v3 file is brought to 4, not 5.
        let p3 = dir.path().join("v3.db");
        v3_file(&p3, 2);
        let s = Store::open(&p3).unwrap();
        assert_eq!(s.schema_version().unwrap(), 4);
    }

    #[test]
    fn finish_safety_split_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(&dir.path().join("x.db")).unwrap();
        s.set_setting("anchor", "a").unwrap();
        s.set_setting("mob_unreadable_7", "u").unwrap();
        s.set_setting("variation", "v").unwrap();
        assert_eq!(s.safety_keys().unwrap().len(), 2);
        let id = Uuid::new_v4();
        s.finish_safety_split(id).unwrap();
        s.finish_safety_split(id).unwrap();
        assert!(s.safety_keys().unwrap().is_empty());
        assert_eq!(s.get_setting("variation").unwrap().as_deref(), Some("v"));
        assert_eq!(s.safety_store_id().unwrap(), Some(id));
        assert_eq!(s.schema_version().unwrap(), 5);
    }

    // Schema v4.

    /// A real v3 file: tracks with old points in `track_points`.
    fn v3_file(path: &Path, old_points: usize) -> Uuid {
        let track = Uuid::new_v4();
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch(SCHEMA_V1).unwrap();
        c.execute_batch(SCHEMA_V2).unwrap();
        c.execute_batch(SCHEMA_V3).unwrap();
        c.execute(
            "INSERT INTO tracks (id, name, started, length_nm, points)
             VALUES (?1, 'Old', ?2, ?3, ?4)",
            params![
                track.to_string(),
                format_time(&Utc::now()),
                old_points.saturating_sub(1) as f64,
                old_points as i64
            ],
        )
        .unwrap();
        for p in track_pts(old_points) {
            c.execute(
                "INSERT INTO track_points (track_id, lat, lon, time) VALUES (?1, ?2, ?3, ?4)",
                params![
                    track.to_string(),
                    p.pos.lat,
                    p.pos.lon,
                    format_time(&p.time.unwrap())
                ],
            )
            .unwrap();
        }
        c.pragma_update(None, "user_version", 3).unwrap();
        track
    }

    fn new_pt(lat: f64, secs: i64) -> TrackPoint {
        TrackPoint {
            pos: LatLon { lat, lon: 80.0 },
            time: Some(Utc.timestamp_opt(1_800_000_000 + secs, 0).unwrap()),
            segment: 0,
        }
    }

    #[test]
    fn migration_from_v3_keeps_points_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v3.db");
        let track = v3_file(&path, 3);
        let s = Store::open(&path).unwrap();
        let ver: i64 = s
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 4);
        s.append_track_point(track, new_pt(10.0, 0)).unwrap();
        s.append_track_point(track, new_pt(10.1, 1)).unwrap();
        let t = s.get_track(track).unwrap();
        let lats: Vec<f64> = t.points.iter().map(|p| p.pos.lat).collect();
        let want = [0.0, 1.0 / 60.0, 2.0 / 60.0, 10.0, 10.1];
        assert_eq!(lats.len(), 5);
        for (a, b) in lats.iter().zip(want) {
            assert!((a - b).abs() < 1e-12, "{lats:?}");
        }
        // The new table's `seq` restarts at 1; the old points still come first.
        let min_seq: i64 = s
            .conn
            .query_row("SELECT MIN(seq) FROM track_points2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(min_seq, 1);
        let old: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM track_points", [], |r| r.get(0))
            .unwrap();
        assert_eq!(old, 3, "no rebuild: old points stay where they were");
        assert_eq!(s.list_tracks().unwrap()[0].points, 5);
    }

    #[test]
    fn point_without_time_round_trips() {
        let (_d, s) = open();
        let id = s.start_track("gpx").unwrap();
        let p = TrackPoint {
            pos: LatLon { lat: 1.0, lon: 2.0 },
            time: None,
            segment: 0,
        };
        s.append_track_point(id, p.clone()).unwrap();
        s.append_track_point(id, new_pt(1.5, 0)).unwrap();
        let t = s.get_track(id).unwrap();
        assert_eq!(t.points[0], p);
        assert!(t.points[1].time.is_some());
    }

    #[test]
    fn a_later_start_does_not_bring_back_the_old_name() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut s = Store::open(&dir.path().join("d.sqlite")).unwrap();
        let id = Uuid::new_v4();
        let start = TrackOp::Start {
            id,
            name: "Old".into(),
            started: Utc::now(),
        };
        s.apply_track_ops(std::slice::from_ref(&start)).unwrap();
        s.rename_track(id, "New").unwrap();
        s.apply_track_ops(&[start]).unwrap();
        assert_eq!(s.get_track(id).unwrap().name, "New");
    }

    #[test]
    fn a_recorded_point_with_no_time_on_either_side_is_no_gap() {
        let dir = tempfile::TempDir::new().unwrap();
        let mut s = Store::open(&dir.path().join("d.sqlite")).unwrap();
        let id = s.start_track("t").unwrap();
        let at = |secs| chrono::DateTime::from_timestamp(secs, 0);
        let point = |time| TrackOp::Point {
            id,
            p: TrackPoint {
                pos: LatLon { lat: 1.0, lon: 2.0 },
                time,
                // The stored points decide, not this.
                segment: 7,
            },
        };
        s.apply_track_ops(&[point(at(0)), point(None), point(at(1000)), point(at(1031))])
            .unwrap();
        let segments: Vec<u32> = s
            .get_track(id)
            .unwrap()
            .points
            .iter()
            .map(|p| p.segment)
            .collect();
        assert_eq!(segments, [0, 0, 0, 1]);
    }

    #[test]
    fn segments_round_trip() {
        let (_d, s) = open();
        let id = s.start_track("segs").unwrap();
        for (i, seg) in [0u32, 0, 1, 1, 2].into_iter().enumerate() {
            let mut p = new_pt(i as f64 * 0.01, i as i64);
            p.segment = seg;
            s.append_track_point(id, p).unwrap();
        }
        let got: Vec<u32> = s
            .get_track(id)
            .unwrap()
            .points
            .iter()
            .map(|p| p.segment)
            .collect();
        assert_eq!(got, vec![0, 0, 1, 1, 2]);
    }

    fn imp1() -> Vec<String> {
        vec!["imp1".to_string()]
    }

    fn hidden_track(s: &Store, new_points: usize, old_points: usize) -> Uuid {
        hidden_track_as(s, "imp1", new_points, old_points)
    }

    fn hidden_track_as(s: &Store, import: &str, new_points: usize, old_points: usize) -> Uuid {
        let id = Uuid::new_v4();
        let key = id.to_string();
        s.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        s.conn
            .execute(
                "INSERT INTO tracks (id, name, started, length_nm, points, import_id)
                 VALUES (?1, 'half', ?2, 0.0, 0, ?3)",
                params![key, format_time(&Utc::now()), import],
            )
            .unwrap();
        {
            let mut ins = s
                .conn
                .prepare(
                    "INSERT INTO track_points2 (track_id, lat, lon, time, segment, import_id)
                     VALUES (?1, ?2, 0.0, NULL, 0, ?3)",
                )
                .unwrap();
            for i in 0..new_points {
                ins.execute(params![key, i as f64 * 1e-6, import]).unwrap();
            }
            let mut old = s
                .conn
                .prepare(
                    "INSERT INTO track_points (track_id, lat, lon, time)
                     VALUES (?1, ?2, 0.0, '2026-12-20T02:00:00Z')",
                )
                .unwrap();
            for i in 0..old_points {
                old.execute(params![key, i as f64 * 1e-6]).unwrap();
            }
        }
        s.conn.execute_batch("COMMIT").unwrap();
        id
    }

    #[test]
    fn hidden_import_rows_not_listed() {
        let (_d, s) = open();
        let shown = wp("Shown", 1.0, 1.0);
        s.save_waypoint(&shown).unwrap();
        let hidden = Uuid::new_v4();
        s.conn
            .execute(
                "INSERT INTO waypoints (id, name, lat, lon, import_id) VALUES (?1, 'H', 0, 0, 'imp1')",
                [hidden.to_string()],
            )
            .unwrap();
        let route = Uuid::new_v4();
        s.conn
            .execute(
                "INSERT INTO routes (id, name, import_id) VALUES (?1, 'H', 'imp1')",
                [route.to_string()],
            )
            .unwrap();
        let track = hidden_track(&s, 3, 0);
        assert_eq!(s.list_waypoints().unwrap(), vec![shown]);
        assert!(s.list_routes().unwrap().is_empty());
        assert!(s.list_tracks().unwrap().is_empty());
        assert!(matches!(s.get_route(route), Err(EngineError::NotFound)));
        assert!(matches!(s.get_track(track), Err(EngineError::NotFound)));
        // Finishing the import (NULL import_id) makes the rows appear.
        s.conn
            .execute("UPDATE tracks SET import_id = NULL", [])
            .unwrap();
        assert_eq!(s.list_tracks().unwrap().len(), 1);
        assert_eq!(s.get_track(track).unwrap().points.len(), 3);
    }

    #[test]
    fn delete_unfinished_imports_in_chunks() {
        let (_d, s) = open();
        let track = hidden_track(&s, 12_000, 0);
        let kept = s.start_track("kept").unwrap();
        s.append_track_point(kept, new_pt(1.0, 0)).unwrap();
        let count = |sql: &str| -> i64 { s.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        // One transaction of at most `chunk` rows: points first, then the track.
        assert_eq!(s.delete_unfinished_imports(5_000, &imp1()).unwrap(), 5_000);
        assert_eq!(count("SELECT COUNT(*) FROM track_points2"), 7_001);
        assert_eq!(s.delete_unfinished_imports(5_000, &imp1()).unwrap(), 5_000);
        assert_eq!(
            count("SELECT COUNT(*) FROM tracks"),
            2,
            "track stays while points remain"
        );
        assert_eq!(s.delete_unfinished_imports(5_000, &imp1()).unwrap(), 2_001);
        assert_eq!(count("SELECT COUNT(*) FROM tracks"), 1);
        assert_eq!(s.delete_unfinished_imports(5_000, &imp1()).unwrap(), 0);
        assert_eq!(count("SELECT COUNT(*) FROM track_points2"), 1);
        assert_eq!(s.get_track(kept).unwrap().points.len(), 1);
        assert!(matches!(s.get_track(track), Err(EngineError::NotFound)));
    }

    #[test]
    fn delete_unfinished_imports_clears_both_tables_and_other_parents() {
        let (_d, s) = open();
        hidden_track(&s, 10, 7);
        s.conn
            .execute(
                "INSERT INTO waypoints (id, name, lat, lon, import_id) VALUES ('w', 'H', 0, 0, 'imp1')",
                [],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO routes (id, name, import_id) VALUES ('r', 'H', 'imp1')",
                [],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO route_points (route_id, idx, wp_id, name, lat, lon)
                 VALUES ('r', 0, 'x', 'p', 0, 0)",
                [],
            )
            .unwrap();
        let mut total = 0;
        loop {
            let n = s.delete_unfinished_imports(4, &imp1()).unwrap();
            assert!(n <= 4);
            if n == 0 {
                break;
            }
            total += n;
        }
        assert_eq!(total, 10 + 7 + 1 + 1 + 1 + 1);
        for t in [
            "tracks",
            "track_points",
            "track_points2",
            "waypoints",
            "routes",
            "route_points",
        ] {
            let n: i64 = s
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{t}");
        }
    }

    #[test]
    fn cleanup_spares_import_ids_not_listed() {
        let (_d, s) = open();
        let stale = hidden_track_as(&s, "old", 30, 5);
        let live = hidden_track_as(&s, "live", 30, 5);
        s.conn
            .execute(
                "INSERT INTO waypoints (id, name, lat, lon, import_id) VALUES ('wl', 'H', 0, 0, 'live')",
                [],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO routes (id, name, import_id) VALUES ('rl', 'H', 'live')",
                [],
            )
            .unwrap();
        let ids = vec!["old".to_string()];
        while s.delete_unfinished_imports(7, &ids).unwrap() > 0 {}
        let count = |sql: &str| -> i64 { s.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            count("SELECT COUNT(*) FROM track_points2 WHERE import_id = 'live'"),
            30
        );
        assert_eq!(count("SELECT COUNT(*) FROM track_points"), 5);
        assert_eq!(count("SELECT COUNT(*) FROM tracks"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM routes"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM waypoints"), 1);
        let _ = (stale, live);
        // An empty list deletes nothing.
        assert_eq!(s.delete_unfinished_imports(100, &[]).unwrap(), 0);
        assert_eq!(count("SELECT COUNT(*) FROM tracks"), 1);
    }

    #[test]
    fn unfinished_import_ids_lists_each_id_once() {
        let (_d, s) = open();
        assert!(s.unfinished_import_ids().unwrap().is_empty());
        hidden_track_as(&s, "a", 2, 0);
        hidden_track_as(&s, "a", 2, 0);
        hidden_track_as(&s, "b", 2, 0);
        s.conn
            .execute(
                "INSERT INTO waypoints (id, name, lat, lon, import_id) VALUES ('w', 'H', 0, 0, 'c')",
                [],
            )
            .unwrap();
        s.conn
            .execute(
                "INSERT INTO routes (id, name, import_id) VALUES ('r', 'H', 'd')",
                [],
            )
            .unwrap();
        s.start_track("shown").unwrap();
        let mut ids = s.unfinished_import_ids().unwrap();
        ids.sort();
        assert_eq!(ids, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn backfill_skips_hidden_tracks() {
        let (_d, s) = open();
        let hidden = hidden_track(&s, 3, 0);
        s.conn
            .execute("UPDATE tracks SET length_nm = NULL, points = NULL", [])
            .unwrap();
        assert_eq!(s.backfill_track_lengths(10).unwrap(), 0);
        let n: Option<i64> = s
            .conn
            .query_row(
                "SELECT points FROM tracks WHERE id = ?1",
                [hidden.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, None);
    }

    #[test]
    fn cleanup_resumes_in_a_new_store_after_a_stop_mid_way() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dhruva.db");
        {
            let s = Store::open(&path).unwrap();
            hidden_track(&s, 25, 5);
            // Two chunks of 10, then the store goes away (a crash or exit).
            assert_eq!(s.delete_unfinished_imports(10, &imp1()).unwrap(), 10);
            assert_eq!(s.delete_unfinished_imports(10, &imp1()).unwrap(), 10);
        }
        let s = Store::open(&path).unwrap();
        let ids = s.unfinished_import_ids().unwrap();
        assert_eq!(ids, vec!["imp1"], "the half-deleted track is still listed");
        while s.delete_unfinished_imports(10, &ids).unwrap() > 0 {}
        for t in ["tracks", "track_points", "track_points2"] {
            let n: i64 = s
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{t}");
        }
        assert!(s.unfinished_import_ids().unwrap().is_empty());
    }

    #[test]
    fn length_continues_across_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v3.db");
        let track = v3_file(&path, 3);
        let s = Store::open(&path).unwrap();
        let last_old = track_pts(3)[2].pos;
        let before = s.list_tracks().unwrap()[0].length_nm;
        assert!((before - 2.0).abs() < 0.01);
        let p = new_pt(1.0, 0);
        let leg = distance_nm(last_old, p.pos);
        s.append_track_point(track, p).unwrap();
        let after = s.list_tracks().unwrap()[0].length_nm;
        assert!(
            (after - before - leg).abs() < 1e-9,
            "{before} {after} {leg}"
        );
        // The quick path does the same.
        let p2 = new_pt(1.5, 1);
        let leg2 = distance_nm(
            LatLon {
                lat: 1.0,
                lon: 80.0,
            },
            p2.pos,
        );
        s.append_track_point(track, p2).unwrap();
        let after2 = s.list_tracks().unwrap()[0].length_nm;
        assert!((after2 - after - leg2).abs() < 1e-9);
    }

    #[test]
    fn backfill_and_list_walk_old_then_new() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v3.db");
        let track = v3_file(&path, 3);
        let s = Store::open(&path).unwrap();
        s.append_track_point(track, new_pt(1.0, 0)).unwrap();
        let want = 2.0
            + distance_nm(
                track_pts(3)[2].pos,
                LatLon {
                    lat: 1.0,
                    lon: 80.0,
                },
            );
        s.conn
            .execute("UPDATE tracks SET length_nm = NULL, points = NULL", [])
            .unwrap();
        // list_tracks works a NULL row out on the spot.
        let l = s.list_tracks().unwrap();
        assert_eq!(l[0].points, 4);
        assert!(
            (l[0].length_nm - want).abs() < 0.01,
            "{} {want}",
            l[0].length_nm
        );
        // So does the backfill.
        s.conn
            .execute("UPDATE tracks SET length_nm = NULL, points = NULL", [])
            .unwrap();
        assert_eq!(s.backfill_track_lengths(10).unwrap(), 1);
        let (len, n): (f64, i64) = s
            .conn
            .query_row("SELECT length_nm, points FROM tracks", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(n, 4);
        assert!((len - want).abs() < 0.01, "{len} {want}");
    }

    #[test]
    fn delete_track_removes_points_from_both_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v3.db");
        let track = v3_file(&path, 5);
        let s = Store::open(&path).unwrap();
        for i in 0..5 {
            s.append_track_point(track, new_pt(1.0 + i as f64, i))
                .unwrap();
        }
        s.delete_track_with(track, 3, std::time::Duration::ZERO, None)
            .unwrap();
        for t in ["tracks", "track_points", "track_points2"] {
            let n: i64 = s
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{t}");
        }
    }

    #[test]
    fn store_is_send() {
        fn needs_send<T: Send>() {}
        needs_send::<Store>();
    }

    #[test]
    fn concurrent_opens_of_a_new_database_all_succeed() {
        // Two engines are plausible (the app swiped away while its engine
        // still runs). Both must migrate a fresh file without clashing.
        for round in 0..20 {
            let dir = tempfile::TempDir::new().unwrap();
            let path = dir.path().join("d.sqlite");
            let n = 8;
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(n));
            let handles: Vec<_> = (0..n)
                .map(|_| {
                    let (b, p) = (barrier.clone(), path.clone());
                    std::thread::spawn(move || {
                        b.wait();
                        Store::open(&p).map(|_| ())
                    })
                })
                .collect();
            for h in handles {
                let r = h.join().unwrap();
                assert!(r.is_ok(), "round {round}: {r:?}");
            }
        }
    }
}
