// SPDX-License-Identifier: GPL-3.0-or-later

//! The safety store: a small SQLite file (`dhruva-safety.sqlite`) holding the
//! state that must survive a restart and must never wait on the big data
//! file: the anchor watch, man overboard, the Boat GPS and route following.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use uuid::Uuid;

use crate::error::EngineError;
use crate::store::enable_wal;

type Result<T> = std::result::Result<T, EngineError>;

/// Name of the safety file, in the data folder next to `dhruva.sqlite`.
pub const SAFETY_FILE: &str = "dhruva-safety.sqlite";

/// How long a safety write waits for a lock. Short, because it runs with
/// the engine's `core` lock held and the alarm must not wait.
pub(crate) const SAFETY_BUSY_TIMEOUT: Duration = Duration::from_millis(250);
/// How long opening the file waits for a lock.
const OPEN_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const SCHEMA_VERSION: i64 = 1;

pub(crate) const KEY_ANCHOR: &str = "anchor";
pub(crate) const KEY_BOAT_GPS: &str = "boat_gps";
pub(crate) const KEY_MOB: &str = "mob";
/// A copy of an unreadable `mob` value, made before any MOB write.
pub(crate) const KEY_MOB_UNREADABLE: &str = "mob_unreadable";
/// The track that records while the MOB is active (`engine::MobTrack`).
pub(crate) const KEY_MOB_TRACK: &str = "mob_track";
pub(crate) const KEY_FOLLOW: &str = "follow";
pub(crate) const KEY_FOLLOW_SUSPENDED: &str = "follow_suspended";
/// `meta` key: the safety state was lost (the file was missing or damaged)
/// and nobody has cleared the `StateLost` MOB yet. Every open sounds again
/// while it is set. The value is the UTC time of the loss.
pub(crate) const META_LOST: &str = "lost";

/// True for the names that live in the safety store (and nowhere else):
/// the seven keys and `mob_unreadable_N` for N from 2 to 99.
pub(crate) fn is_safety_key(key: &str) -> bool {
    if matches!(
        key,
        KEY_ANCHOR
            | KEY_BOAT_GPS
            | KEY_MOB
            | KEY_MOB_UNREADABLE
            | KEY_MOB_TRACK
            | KEY_FOLLOW
            | KEY_FOLLOW_SUSPENDED
    ) {
        return true;
    }
    let Some(n) = key
        .strip_prefix(KEY_MOB_UNREADABLE)
        .and_then(|rest| rest.strip_prefix('_'))
    else {
        return false;
    };
    // Digits only (no sign, no spaces), as `format!("{KEY}_{n}")` writes it.
    !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && !n.starts_with('0')
        && n.parse::<u32>().is_ok_and(|n| (2..=99).contains(&n))
}

/// Why the safety file could not be opened.
#[derive(Debug)]
pub(crate) enum SafetyOpenError {
    /// Not a database, or it fails its integrity check.
    Corrupt(String),
    /// Another process held the lock for the whole open wait.
    Locked(String),
    /// Anything else (a newer schema, a disk error, ...).
    Other(EngineError),
}

fn classify(e: rusqlite::Error) -> SafetyOpenError {
    use rusqlite::ErrorCode::*;
    if let rusqlite::Error::SqliteFailure(f, _) = &e {
        match f.code {
            NotADatabase | DatabaseCorrupt => return SafetyOpenError::Corrupt(e.to_string()),
            DatabaseBusy | DatabaseLocked => return SafetyOpenError::Locked(e.to_string()),
            _ => {}
        }
    }
    SafetyOpenError::Other(e.into())
}

/// The safety store. `Send` but not `Sync`: the engine keeps it inside
/// `core`, behind a `Mutex`.
pub(crate) struct SafetyStore {
    conn: Connection,
    /// Test hook: every write fails while set.
    fail_writes: std::cell::Cell<bool>,
    /// Test hook: write tries so far (each may wait the busy timeout).
    attempts: std::cell::Cell<u64>,
}

impl SafetyStore {
    /// Open the file, creating it if missing. The schema is made in one
    /// IMMEDIATE transaction, so engines opening a new file at once cannot
    /// clash. Afterwards writes wait only `SAFETY_BUSY_TIMEOUT`.
    pub fn open(path: &Path) -> std::result::Result<SafetyStore, SafetyOpenError> {
        let mut conn = Connection::open(path).map_err(classify)?;
        // This connection is used under `core`: its commits never run a
        // checkpoint; the checkpoint thread does.
        crate::checkpoint::install(&mut conn).map_err(classify)?;
        conn.busy_timeout(OPEN_BUSY_TIMEOUT).map_err(classify)?;
        let mode = enable_wal(&conn, OPEN_BUSY_TIMEOUT).map_err(classify)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(SafetyOpenError::Other(EngineError::Store(format!(
                "could not enable WAL (journal mode is {mode})"
            ))));
        }
        // With FULL every commit is on disk before it returns: an armed
        // anchor watch must not be lost to a power cut.
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(classify)?;
        let mut store = SafetyStore {
            conn,
            fail_writes: std::cell::Cell::new(false),
            attempts: std::cell::Cell::new(0),
        };
        store.migrate()?;
        match quick_check(&store.conn) {
            Ok(None) => {}
            Ok(Some(text)) => return Err(SafetyOpenError::Corrupt(text)),
            Err(e) => return Err(classify(e)),
        }
        store
            .conn
            .busy_timeout(SAFETY_BUSY_TIMEOUT)
            .map_err(classify)?;
        Ok(store)
    }

    fn migrate(&mut self) -> std::result::Result<(), SafetyOpenError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(classify)?;
        let version: i64 = tx
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(classify)?;
        if version > SCHEMA_VERSION {
            return Err(SafetyOpenError::Other(EngineError::Store(format!(
                "safety file version {version} is newer than this app supports ({SCHEMA_VERSION})"
            ))));
        }
        if version < 1 {
            tx.execute_batch(
                "CREATE TABLE state (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
                 CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);",
            )
            .map_err(classify)?;
            tx.execute(
                "INSERT INTO meta (key, value) VALUES ('store_id', ?1)",
                params![Uuid::new_v4().to_string()],
            )
            .map_err(classify)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(classify)?;
        }
        tx.commit().map_err(classify)
    }

    /// True until `meta.migrated` is set (by the split from the main file).
    /// A read error is an error, not "new": "new" makes the split copy keys
    /// from main, which could bring back old state.
    pub fn is_new(&self) -> Result<bool> {
        Ok(self.meta("migrated")?.is_none())
    }

    pub fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM state WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.check_writes()?;
        self.conn.execute(
            "INSERT INTO state (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        self.check_writes()?;
        self.conn
            .execute("DELETE FROM state WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// Set and delete several keys in one IMMEDIATE transaction: all or none.
    pub fn write(&mut self, set: &[(&str, &str)], delete: &[&str]) -> Result<()> {
        self.check_writes()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (k, v) in set {
            tx.execute(
                "INSERT INTO state (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?2",
                params![k, v],
            )?;
        }
        for k in delete {
            tx.execute("DELETE FROM state WHERE key = ?1", params![k])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Delete a `meta` key.
    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.check_writes()?;
        self.conn
            .execute("DELETE FROM meta WHERE key = ?1", params![key])?;
        Ok(())
    }

    /// A new store that replaces a lost one: `migrated` is set (so the
    /// split never copies main's old keys into it) and `lost` records the
    /// loss, in one transaction.
    pub fn mark_lost(&mut self, now: DateTime<Utc>) -> Result<()> {
        let tx = self.tx()?;
        let stamp = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        tx.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES ('migrated', ?1)",
            params![stamp],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
            params![META_LOST, stamp],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// An IMMEDIATE transaction, for the split from the main file.
    pub(crate) fn tx(&mut self) -> Result<Transaction<'_>> {
        self.check_writes()?;
        Ok(self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?)
    }

    /// Run `f` with the long open wait (5 s) instead of the short write
    /// wait, for the split at open, then put the short wait back (also when
    /// `f` fails).
    pub(crate) fn with_open_wait<T>(&mut self, f: impl FnOnce(&mut SafetyStore) -> T) -> Result<T> {
        self.conn.busy_timeout(OPEN_BUSY_TIMEOUT)?;
        let out = f(self);
        self.conn.busy_timeout(SAFETY_BUSY_TIMEOUT)?;
        Ok(out)
    }

    /// `PRAGMA synchronous` of this connection (2 is FULL). Test hook.
    #[doc(hidden)]
    pub(crate) fn synchronous(&self) -> i64 {
        self.conn
            .query_row("PRAGMA synchronous", [], |r| r.get(0))
            .unwrap_or(-1)
    }

    /// Test hook: while on, every write fails.
    #[doc(hidden)]
    pub fn fail_writes(&self, on: bool) {
        self.fail_writes.set(on);
    }

    /// Test hook: how many writes were tried.
    #[doc(hidden)]
    pub fn write_attempts(&self) -> u64 {
        self.attempts.get()
    }

    fn check_writes(&self) -> Result<()> {
        self.attempts.set(self.attempts.get() + 1);
        if self.fail_writes.get() {
            return Err(EngineError::Store("writes switched off for a test".into()));
        }
        Ok(())
    }
}

/// The safety store as `core` holds it: open, or `Waiting` while the file
/// is locked past the open wait. Every read and write fails while waiting,
/// so an arm is refused and a MOB stays in memory with "NOT SAVED". The
/// thread `dhruva-safety-open` swaps in the real store when it opens.
pub(crate) enum SafetySlot {
    Open(SafetyStore),
    Waiting,
}

impl SafetySlot {
    fn waiting() -> EngineError {
        EngineError::Store("the safety file is locked; it is tried again every 10 s".into())
    }

    pub fn is_open(&self) -> bool {
        matches!(self, SafetySlot::Open(_))
    }

    /// The store, or the error every call gives while waiting.
    pub fn store(&self) -> Result<&SafetyStore> {
        match self {
            SafetySlot::Open(s) => Ok(s),
            SafetySlot::Waiting => Err(Self::waiting()),
        }
    }

    fn open_store_mut(&mut self) -> Result<&mut SafetyStore> {
        match self {
            SafetySlot::Open(s) => Ok(s),
            SafetySlot::Waiting => Err(Self::waiting()),
        }
    }

    pub fn get(&self, key: &str) -> Result<Option<String>> {
        self.store()?.get(key)
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.store()?.set(key, value)
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        self.store()?.delete(key)
    }

    pub fn write(&mut self, set: &[(&str, &str)], delete: &[&str]) -> Result<()> {
        self.open_store_mut()?.write(set, delete)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.store()?.meta(key)
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.store()?.delete_meta(key)
    }

    pub fn mark_lost(&mut self, now: DateTime<Utc>) -> Result<()> {
        self.open_store_mut()?.mark_lost(now)
    }

    /// `PRAGMA synchronous` of the connection; -1 while waiting. Test hook.
    #[doc(hidden)]
    pub fn synchronous(&self) -> i64 {
        match self {
            SafetySlot::Open(s) => s.synchronous(),
            SafetySlot::Waiting => -1,
        }
    }

    /// `PRAGMA wal_autocheckpoint` of the connection; -1 while waiting.
    /// Test hook.
    #[doc(hidden)]
    pub fn autocheckpoint(&self) -> i64 {
        match self {
            SafetySlot::Open(s) => s
                .conn
                .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
                .unwrap_or(-1),
            SafetySlot::Waiting => -1,
        }
    }

    /// Test hook: write tries so far (0 while waiting).
    #[doc(hidden)]
    pub fn write_attempts(&self) -> u64 {
        match self {
            SafetySlot::Open(s) => s.write_attempts(),
            SafetySlot::Waiting => 0,
        }
    }

    /// Test hook: while on, every write fails.
    #[doc(hidden)]
    pub fn fail_writes(&self, on: bool) {
        if let SafetySlot::Open(s) = self {
            s.fail_writes(on);
        }
    }
}

/// `None` if SQLite's quick check passes, else its first complaint.
pub(crate) fn quick_check(conn: &Connection) -> rusqlite::Result<Option<String>> {
    let first: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    Ok((first != "ok").then_some(first))
}

/// Move a bad safety file (and its `-wal` and `-shm`) aside as
/// `<name>.bad-<YYYYMMDDTHHMMSSZ>`. If that name is taken, `-2`, `-3` and so
/// on are added; nothing is ever overwritten. Returns the new main path.
pub(crate) fn keep_bad(path: &Path, now: DateTime<Utc>) -> std::io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("no file name"))?
        .to_string_lossy()
        .into_owned();
    let stamp = now.format("%Y%m%dT%H%M%SZ");
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut n = 1u32;
    let base = loop {
        let base = if n == 1 {
            format!("{name}.bad-{stamp}")
        } else {
            format!("{name}.bad-{stamp}-{n}")
        };
        let taken = ["", "-wal", "-shm"]
            .iter()
            .any(|s| dir.join(format!("{base}{s}")).exists());
        if !taken {
            break base;
        }
        n += 1;
    };
    // The main file goes last: a kill part way must not leave a stale `-wal`
    // beside a missing main file, which SQLite could replay into a new one.
    for suffix in ["-wal", "-shm", ""] {
        let from = dir.join(format!("{name}{suffix}"));
        let to = dir.join(format!("{base}{suffix}"));
        match std::fs::rename(&from, &to) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !suffix.is_empty() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(dir.join(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> tempfile::TempDir {
        tempfile::TempDir::new().unwrap()
    }

    fn pragma(path: &Path, name: &str) -> i64 {
        let c = Connection::open(path).unwrap();
        c.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn open_creates_wal_full_v1() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let s = SafetyStore::open(&p).unwrap();
        let mode: String = s
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let sync: i64 = s
            .conn
            .query_row("PRAGMA synchronous", [], |r| r.get(0))
            .unwrap();
        assert_eq!(sync, 2);
        assert_eq!(pragma(&p, "user_version"), 1);
        assert!(s.is_new().unwrap());
        assert!(s.meta("store_id").unwrap().is_some());
        let timeout: i64 = s
            .conn
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert_eq!(timeout, 250);
        // No checkpoint inside a commit: this connection is used under
        // `core` (issue #43).
        let auto: i64 = s
            .conn
            .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
            .unwrap();
        assert_eq!(auto, 0);
    }

    #[test]
    fn open_wait_is_long_inside_and_short_after() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let mut s = SafetyStore::open(&p).unwrap();
        let timeout = |s: &SafetyStore| -> i64 {
            s.conn
                .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
                .unwrap()
        };
        let inside = s.with_open_wait(|s| timeout(s)).unwrap();
        assert_eq!(inside, 5000);
        assert_eq!(timeout(&s), 250);
        assert_eq!(s.synchronous(), 2);
    }

    #[test]
    fn round_trip_and_reopen() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let id;
        {
            let s = SafetyStore::open(&p).unwrap();
            id = s.meta("store_id").unwrap();
            assert_eq!(s.get(KEY_ANCHOR).unwrap(), None);
            s.set(KEY_ANCHOR, "a1").unwrap();
            s.set(KEY_ANCHOR, "a2").unwrap();
            s.set(KEY_MOB, "m").unwrap();
            s.delete(KEY_MOB).unwrap();
        }
        let s = SafetyStore::open(&p).unwrap();
        assert_eq!(s.get(KEY_ANCHOR).unwrap().as_deref(), Some("a2"));
        assert_eq!(s.get(KEY_MOB).unwrap(), None);
        assert_eq!(s.meta("store_id").unwrap(), id);
    }

    #[test]
    fn mark_lost_sets_migrated_and_lost_once() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let mut s = SafetyStore::open(&p).unwrap();
        let t1: DateTime<Utc> = "2026-12-22T10:00:00Z".parse().unwrap();
        s.mark_lost(t1).unwrap();
        assert!(
            !s.is_new().unwrap(),
            "a store that replaces a lost one is migrated"
        );
        assert_eq!(
            s.meta(META_LOST).unwrap().as_deref(),
            Some("2026-12-22T10:00:00Z")
        );
        // A second call keeps the first time.
        s.mark_lost(t1 + chrono::Duration::seconds(60)).unwrap();
        assert_eq!(
            s.meta(META_LOST).unwrap().as_deref(),
            Some("2026-12-22T10:00:00Z")
        );
        s.delete_meta(META_LOST).unwrap();
        assert_eq!(s.meta(META_LOST).unwrap(), None);
        assert!(!s.is_new().unwrap());
    }

    #[test]
    fn a_waiting_slot_refuses_every_read_and_write() {
        let mut slot = SafetySlot::Waiting;
        assert!(!slot.is_open());
        assert!(slot.get(KEY_ANCHOR).is_err());
        assert!(slot.set(KEY_ANCHOR, "x").is_err());
        assert!(slot.delete(KEY_ANCHOR).is_err());
        assert!(slot.write(&[(KEY_MOB, "x")], &[]).is_err());
        assert!(slot.meta("store_id").is_err());
        assert!(slot.delete_meta(META_LOST).is_err());
    }

    #[test]
    fn write_is_all_or_nothing() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let mut s = SafetyStore::open(&p).unwrap();
        s.set(KEY_MOB, "old").unwrap();
        Connection::open(&p)
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE INSERT ON state WHEN NEW.key = 'bad'
                 BEGIN SELECT RAISE(ABORT, 'refused'); END;",
            )
            .unwrap();
        let r = s.write(&[(KEY_ANCHOR, "x"), ("bad", "y")], &[KEY_MOB]);
        assert!(r.is_err());
        assert_eq!(s.get(KEY_ANCHOR).unwrap(), None);
        assert_eq!(s.get(KEY_MOB).unwrap().as_deref(), Some("old"));
        // Without the bad row it all happens.
        s.write(&[(KEY_ANCHOR, "x")], &[KEY_MOB]).unwrap();
        assert_eq!(s.get(KEY_ANCHOR).unwrap().as_deref(), Some("x"));
        assert_eq!(s.get(KEY_MOB).unwrap(), None);
    }

    #[test]
    fn writes_wait_250ms_not_5s() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let s = SafetyStore::open(&p).unwrap();
        let other = Connection::open(&p).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        let t = std::time::Instant::now();
        let r = s.set(KEY_ANCHOR, "x");
        assert!(r.is_err());
        assert!(
            t.elapsed() < Duration::from_millis(600),
            "{:?}",
            t.elapsed()
        );
        other.execute_batch("ROLLBACK").unwrap();
        s.set(KEY_ANCHOR, "x").unwrap();
    }

    /// Deterministic pseudo-random bytes (xorshift), no extra dependency.
    fn noise(len: usize) -> Vec<u8> {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn garbage_file_is_corrupt() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        std::fs::write(&p, noise(4096)).unwrap();
        match SafetyStore::open(&p) {
            Err(SafetyOpenError::Corrupt(_)) => {}
            other => panic!("expected Corrupt, got {:?}", other.map(|_| ())),
        }
    }

    #[test]
    fn newer_version_refused() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        drop(SafetyStore::open(&p).unwrap());
        Connection::open(&p)
            .unwrap()
            .pragma_update(None, "user_version", 2)
            .unwrap();
        match SafetyStore::open(&p) {
            Err(SafetyOpenError::Other(_)) => {}
            other => panic!("expected Other, got {:?}", other.map(|_| ())),
        }
    }

    #[test]
    fn eight_opens_of_a_new_file_all_succeed() {
        for round in 0..20 {
            let d = dir();
            let path = d.path().join(SAFETY_FILE);
            let n = 8;
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(n));
            let handles: Vec<_> = (0..n)
                .map(|_| {
                    let (b, p) = (barrier.clone(), path.clone());
                    std::thread::spawn(move || {
                        b.wait();
                        SafetyStore::open(&p).map(|_| ())
                    })
                })
                .collect();
            for h in handles {
                let r = h.join().unwrap();
                assert!(r.is_ok(), "round {round}: {r:?}");
            }
            // One store id, whoever won.
            let s = SafetyStore::open(&path).unwrap();
            assert!(s.meta("store_id").unwrap().is_some());
        }
    }

    #[test]
    fn keep_bad_never_overwrites() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let now = Utc::now();
        std::fs::write(&p, b"one").unwrap();
        std::fs::write(d.path().join(format!("{SAFETY_FILE}-wal")), b"w1").unwrap();
        let a = keep_bad(&p, now).unwrap();
        assert!(!p.exists());
        std::fs::write(&p, b"two").unwrap();
        let b = keep_bad(&p, now).unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(&a).unwrap(), b"one");
        assert_eq!(std::fs::read(&b).unwrap(), b"two");
        assert!(
            a.to_string_lossy()
                .contains(&format!(".bad-{}", now.format("%Y%m%dT%H%M%SZ")))
        );
        let wal_a = PathBuf::from(format!("{}-wal", a.display()));
        assert_eq!(std::fs::read(wal_a).unwrap(), b"w1");
        let c = keep_bad(&p, now);
        assert!(c.is_err(), "no file left to move");
    }

    #[test]
    fn is_new_reports_a_read_error() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let s = SafetyStore::open(&p).unwrap();
        assert!(s.is_new().unwrap());
        Connection::open(&p)
            .unwrap()
            .execute_batch("DROP TABLE meta")
            .unwrap();
        assert!(s.is_new().is_err(), "an unreadable meta is not 'new'");
    }

    #[test]
    fn keep_bad_moves_wal_and_shm_before_main() {
        let d = dir();
        let p = d.path().join(SAFETY_FILE);
        let now = Utc::now();
        for (suffix, body) in [("", "m"), ("-wal", "w"), ("-shm", "s")] {
            std::fs::write(d.path().join(format!("{SAFETY_FILE}{suffix}")), body).unwrap();
        }
        let a = keep_bad(&p, now).unwrap();
        for (suffix, body) in [("", "m"), ("-wal", "w"), ("-shm", "s")] {
            assert!(!d.path().join(format!("{SAFETY_FILE}{suffix}")).exists());
            let moved = PathBuf::from(format!("{}{suffix}", a.display()));
            assert_eq!(std::fs::read(moved).unwrap(), body.as_bytes());
        }
        // A kill after the side files moved must leave no stale `-wal`
        // beside the main file. With no main file the call fails, but the
        // side files have been moved first.
        let d2 = dir();
        let p2 = d2.path().join(SAFETY_FILE);
        std::fs::write(d2.path().join(format!("{SAFETY_FILE}-wal")), "w").unwrap();
        std::fs::write(d2.path().join(format!("{SAFETY_FILE}-shm")), "s").unwrap();
        assert!(keep_bad(&p2, now).is_err());
        assert!(!d2.path().join(format!("{SAFETY_FILE}-wal")).exists());
        assert!(!d2.path().join(format!("{SAFETY_FILE}-shm")).exists());
    }

    #[test]
    fn is_safety_key_cases() {
        for k in [
            "anchor",
            "boat_gps",
            "mob",
            "mob_unreadable",
            "mob_unreadable_7",
            "mob_unreadable_2",
            "mob_unreadable_99",
            "follow",
            "follow_suspended",
        ] {
            assert!(is_safety_key(k), "{k}");
        }
        for k in [
            "mob_unreadable_x",
            "mob_unreadable_1",
            "mob_unreadable_100",
            "mob_unreadable_",
            "mob_unreadable_+7",
            "variation",
            "s52",
            "recording_track",
        ] {
            assert!(!is_safety_key(k), "{k}");
        }
    }
}
