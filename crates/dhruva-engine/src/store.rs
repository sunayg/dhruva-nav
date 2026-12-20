// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;

use dhruva_charts::{ChartGroup, GroupElement};

use chrono::{DateTime, SecondsFormat, Utc};
use dhruva_core::{LatLon, distance_nm};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;

use crate::error::EngineError;
use crate::model::{Route, RouteSummary, StoredElement, Track, TrackPoint, TrackSummary, Waypoint};

type Result<T> = std::result::Result<T, EngineError>;

/// Schema version stored in `PRAGMA user_version`.
const SCHEMA_VERSION: i64 = 2;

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

fn parse_time(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| bad("time", e))
}

fn format_time(t: &DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Nanos, true)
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

/// Switch to WAL (stored in the file, so later opens find it on). The
/// switch needs an exclusive lock and SQLite does not call the busy handler
/// for it, so while another connection opens the same new file it is
/// retried for up to the busy timeout.
fn enable_wal(conn: &Connection) -> Result<String> {
    let deadline = std::time::Instant::now() + BUSY_TIMEOUT;
    loop {
        // journal_mode returns a row, so query it rather than execute it.
        match conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0)) {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DatabaseBusy
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r => return Ok(r?),
        }
    }
}

/// How long to wait for another connection's lock.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Persistent storage in one SQLite file (WAL mode).
///
/// `Send` but not `Sync`: the engine keeps it behind a `Mutex`.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Open or create the database at `path`, migrating the schema.
    pub fn open(path: &Path) -> Result<Store> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let mode = enable_wal(&conn)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(EngineError::Store(format!(
                "could not enable WAL (journal mode is {mode})"
            )));
        }
        // Set explicitly (WAL's default is NORMAL): with FULL every commit is
        // on disk before it returns. The armed anchor watch is restored from
        // the `anchor` setting after a crash or power loss, so a lost commit
        // could leave the boat unwatched.
        conn.pragma_update(None, "synchronous", "FULL")?;
        let mut store = Store { conn };
        store.migrate()?;
        Ok(store)
    }

    /// Read the schema version and upgrade it in one IMMEDIATE transaction
    /// (the write lock is taken first), so two processes opening a new file
    /// at once cannot both see version 0 and both create the tables.
    fn migrate(&mut self) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(EngineError::Store(format!(
                "database schema version {version} is newer than this app supports ({SCHEMA_VERSION})"
            )));
        }
        if version < 1 {
            tx.execute_batch(SCHEMA_V1)?;
            tx.pragma_update(None, "user_version", 1)?;
        }
        if version < 2 {
            tx.execute_batch(SCHEMA_V2)?;
            tx.pragma_update(None, "user_version", 2)?;
        }
        tx.commit()?;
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
        self.conn.execute(
            "INSERT INTO waypoints (id, name, lat, lon) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = ?2, lat = ?3, lon = ?4",
            params![w.id.to_string(), w.name, w.pos.lat, w.pos.lon],
        )?;
        Ok(())
    }

    pub fn list_waypoints(&self) -> Result<Vec<Waypoint>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, lat, lon FROM waypoints ORDER BY rowid")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, f64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, name, lat, lon) = row?;
            out.push(Waypoint {
                id: parse_uuid(&id)?,
                name,
                pos: LatLon { lat, lon },
            });
        }
        Ok(out)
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
                "INSERT INTO route_points (route_id, idx, wp_id, name, lat, lon)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for (i, p) in r.points.iter().enumerate() {
                ins.execute(params![
                    id,
                    i as i64,
                    p.id.to_string(),
                    p.name,
                    p.pos.lat,
                    p.pos.lon
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn route_points(&self, id: &str) -> Result<Vec<Waypoint>> {
        let mut stmt = self.conn.prepare(
            "SELECT wp_id, name, lat, lon FROM route_points
             WHERE route_id = ?1 ORDER BY idx",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, f64>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (wp_id, name, lat, lon) = row?;
            out.push(Waypoint {
                id: parse_uuid(&wp_id)?,
                name,
                pos: LatLon { lat, lon },
            });
        }
        Ok(out)
    }

    pub fn get_route(&self, id: Uuid) -> Result<Route> {
        let key = id.to_string();
        let name: String = self
            .conn
            .query_row("SELECT name FROM routes WHERE id = ?1", [&key], |r| {
                r.get(0)
            })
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
            .prepare("SELECT id, name FROM routes ORDER BY rowid")?;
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
            "INSERT INTO tracks (id, name, started) VALUES (?1, ?2, ?3)",
            params![id.to_string(), name, format_time(&Utc::now())],
        )?;
        Ok(id)
    }

    /// Append one point. `NotFound` if the track does not exist.
    pub fn append_track_point(&self, id: Uuid, p: TrackPoint) -> Result<()> {
        // INSERT..SELECT adds the row only when the track exists, in one statement.
        let n = self.conn.execute(
            "INSERT INTO track_points (track_id, lat, lon, time)
             SELECT id, ?2, ?3, ?4 FROM tracks WHERE id = ?1",
            params![id.to_string(), p.pos.lat, p.pos.lon, format_time(&p.time)],
        )?;
        if n == 0 {
            return Err(EngineError::NotFound);
        }
        Ok(())
    }

    pub fn get_track(&self, id: Uuid) -> Result<Track> {
        let key = id.to_string();
        let name: String = self
            .conn
            .query_row("SELECT name FROM tracks WHERE id = ?1", [&key], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or(EngineError::NotFound)?;
        let mut stmt = self
            .conn
            .prepare("SELECT lat, lon, time FROM track_points WHERE track_id = ?1 ORDER BY seq")?;
        let rows = stmt.query_map([&key], |r| {
            Ok((
                r.get::<_, f64>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut points = Vec::new();
        for row in rows {
            let (lat, lon, time) = row?;
            points.push(TrackPoint {
                pos: LatLon { lat, lon },
                time: parse_time(&time)?,
            });
        }
        Ok(Track { id, name, points })
    }

    pub fn list_tracks(&self) -> Result<Vec<TrackSummary>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, started FROM tracks ORDER BY rowid")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (key, name, started) = row?;
            out.push(TrackSummary {
                id: parse_uuid(&key)?,
                name,
                started: parse_time(&started)?,
                length_nm: self.track_length_nm(&key)?,
            });
        }
        Ok(out)
    }

    /// Length without loading timestamps.
    fn track_length_nm(&self, key: &str) -> Result<f64> {
        let mut stmt = self
            .conn
            .prepare("SELECT lat, lon FROM track_points WHERE track_id = ?1 ORDER BY seq")?;
        let rows = stmt.query_map([key], |r| {
            Ok(LatLon {
                lat: r.get(0)?,
                lon: r.get(1)?,
            })
        })?;
        let mut total = 0.0;
        let mut prev: Option<LatLon> = None;
        for row in rows {
            let p = row?;
            if let Some(q) = prev {
                total += distance_nm(q, p);
            }
            prev = Some(p);
        }
        Ok(total)
    }

    /// Deleting a track that does not exist is not an error.
    pub fn delete_track(&self, id: Uuid) -> Result<()> {
        self.conn
            .execute("DELETE FROM tracks WHERE id = ?1", [id.to_string()])?;
        Ok(())
    }

    // Settings.

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> Result<()> {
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
                time: Utc.timestamp_opt(1_700_000_000 + t, 123_000_000).unwrap(),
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
        assert_eq!(ver, 2);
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
        assert_eq!(ver, 2);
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

    #[test]
    fn rejects_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.db");
        drop(Store::open(&path).unwrap());
        let c = rusqlite::Connection::open(&path).unwrap();
        c.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(matches!(Store::open(&path), Err(EngineError::Store(_))));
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
