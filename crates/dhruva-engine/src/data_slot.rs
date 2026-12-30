// SPDX-License-Identifier: GPL-3.0-or-later

//! The main data file (`dhruva.sqlite`) as the engine holds it: open, or
//! unavailable with a reason. Lives in `Inner.data`, outside `core`, so the
//! anchor watch, fixes and alarms never wait on it.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::EngineError;
use crate::safety_store::quick_check;
use crate::store::Store;

/// Said while the first try at the main file has not ended.
pub(crate) const OPENING_MESSAGE: &str = "Marks, routes and tracks are still opening.";

/// Said once when the main file was missing and a new one was made.
pub(crate) const MISSING_NOTICE: &str =
    "Marks, routes and tracks file was missing; a new one was started.";

/// How long a probe of the main file waits for a lock. Short: the probe
/// is a read-only look, and a lock it cannot wait out is "locked", at once.
/// With the open's own 5 s wait that keeps lock detection near 5 s in all,
/// not 10.
const PROBE_BUSY: Duration = Duration::from_millis(250);
/// How long the second connection waits for a lock when it opens.
const AUX_BUSY: Duration = Duration::from_secs(5);

/// The text for the app when main could not be opened.
pub(crate) fn could_not_open(reason: &str) -> String {
    format!(
        "Marks, routes and tracks could not be opened: {reason}. The file has not been changed."
    )
}

/// Why `Store::open` failed.
#[derive(Debug)]
pub(crate) enum MainOpenError {
    /// Not a database, or damaged.
    Corrupt(String),
    /// Another connection held the lock for the whole wait.
    Locked(String),
    /// Anything else (a newer schema, a disk error, ...).
    Other(EngineError),
}

impl From<MainOpenError> for EngineError {
    fn from(e: MainOpenError) -> Self {
        match e {
            MainOpenError::Corrupt(m) | MainOpenError::Locked(m) => EngineError::Store(m),
            MainOpenError::Other(e) => e,
        }
    }
}

pub(crate) fn classify_main(e: rusqlite::Error) -> MainOpenError {
    use rusqlite::ErrorCode::*;
    if let rusqlite::Error::SqliteFailure(f, _) = &e {
        match f.code {
            NotADatabase | DatabaseCorrupt => return MainOpenError::Corrupt(e.to_string()),
            DatabaseBusy | DatabaseLocked => return MainOpenError::Locked(e.to_string()),
            _ => {}
        }
    }
    MainOpenError::Other(e.into())
}

/// What opening the main file gave.
pub(crate) enum MainOpen {
    Open {
        store: Store,
        /// The file was not there and has been made.
        created: bool,
    },
    Down(DataStoreError),
}

/// Open the main file at `path` for the engine. Waits as long as the open
/// lock wait (5 s). A file that exists is first checked on a read-only
/// connection, so a damaged one is never written to: nothing is moved,
/// deleted or rewritten.
pub(crate) fn open_main(path: &Path) -> MainOpen {
    // An empty file is a file that is not there: SQLite starts it afresh,
    // and the app says so.
    let existed = std::fs::metadata(path).is_ok_and(|m| m.len() > 0);
    if existed {
        match probe(path) {
            Ok(()) | Err(MainOpenError::Other(_)) => {}
            Err(e) => return MainOpen::Down(down(e)),
        }
    }
    match Store::open_checked(path) {
        Ok(store) => MainOpen::Open {
            store,
            created: !existed,
        },
        Err(e) => MainOpen::Down(down(e)),
    }
}

fn down(e: MainOpenError) -> DataStoreError {
    match e {
        // A damaged file is never retried; the user may start a new one.
        MainOpenError::Corrupt(why) => DataStoreError {
            message: could_not_open(&why),
            can_start_new: true,
            cause: DataStoreCause::Damaged,
        },
        MainOpenError::Locked(why) => DataStoreError {
            message: could_not_open(&why),
            can_start_new: false,
            cause: DataStoreCause::InUse,
        },
        MainOpenError::Other(e) => DataStoreError {
            message: could_not_open(&e.to_string()),
            can_start_new: false,
            cause: DataStoreCause::Other,
        },
    }
}

/// Read-only check of an existing file: a database, and `quick_check` ok.
fn probe(path: &Path) -> std::result::Result<(), MainOpenError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(classify_main)?;
    conn.busy_timeout(PROBE_BUSY).map_err(classify_main)?;
    match quick_check(&conn) {
        Ok(None) => Ok(()),
        Ok(Some(first)) => Err(MainOpenError::Corrupt(first)),
        Err(e) => Err(classify_main(e)),
    }
}

/// Which kind of thing keeps the main data file closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataStoreCause {
    /// The first try at opening it has not ended.
    Opening,
    /// Not a database, or damaged. Never retried.
    Damaged,
    /// Another connection holds its lock. Retried.
    InUse,
    /// Anything else (a newer schema, a disk error, ...). Retried.
    Other,
}

/// Why the main data file cannot be used, in words for the user.
#[derive(Debug, Clone, PartialEq)]
pub struct DataStoreError {
    /// Shown as it is.
    pub message: String,
    /// Whether the user may start a new, empty data file.
    pub can_start_new: bool,
    /// For the app, which never reads `message` to tell the cases apart.
    pub cause: DataStoreCause,
}

/// The main store, or the reason there is none.
pub(crate) enum DataSlot {
    Open(Store),
    Unavailable(DataStoreError),
}

impl DataSlot {
    /// The open store, or `DataUnavailable` with the stored message.
    pub(crate) fn store(&mut self) -> Result<&mut Store, EngineError> {
        match self {
            DataSlot::Open(s) => Ok(s),
            DataSlot::Unavailable(e) => Err(EngineError::DataUnavailable(e.message.clone())),
        }
    }
}

thread_local! {
    /// How often this thread has asked for the `aux` connection (test hook).
    static AUX_GETS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How often the calling thread has asked for the `aux` connection.
pub(crate) fn aux_gets_on_this_thread() -> u64 {
    AUX_GETS.with(std::cell::Cell::get)
}

/// The second connection to main, for reads and long deletes. Opened when
/// first needed, and closed while main is unavailable.
pub(crate) struct Aux {
    path: PathBuf,
    store: Mutex<Option<Store>>,
    /// While set, main is unavailable and this is why. A leaf lock.
    down: Mutex<Option<String>>,
    /// Reads on it end at their time budget (`Store::limit_reads`): the
    /// plugins' connection.
    limited: bool,
}

/// The second connection, held. Derefs to the store.
pub(crate) struct AuxGuard<'a>(MutexGuard<'a, Option<Store>>);

impl std::ops::Deref for AuxGuard<'_> {
    type Target = Store;
    fn deref(&self) -> &Store {
        // `Aux::get` only hands out a guard with the store in it.
        self.0.as_ref().unwrap_or_else(|| unreachable!())
    }
}

impl std::ops::DerefMut for AuxGuard<'_> {
    fn deref_mut(&mut self) -> &mut Store {
        self.0.as_mut().unwrap_or_else(|| unreachable!())
    }
}

impl Aux {
    /// Starts closed and unavailable with `why`.
    pub(crate) fn new(path: PathBuf, why: &str) -> Aux {
        Aux {
            path,
            store: Mutex::new(None),
            down: Mutex::new(Some(why.to_string())),
            limited: false,
        }
    }

    /// Like [`Aux::new`], for plugin reads: every read is held to a time
    /// budget.
    pub(crate) fn for_plugins(path: PathBuf, why: &str) -> Aux {
        Aux {
            limited: true,
            ..Aux::new(path, why)
        }
    }

    fn down(&self) -> MutexGuard<'_, Option<String>> {
        self.down.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Main is unavailable: refuse, and let go of the file. Waits for an
    /// operation running on the connection.
    pub(crate) fn set_down(&self, why: &str) {
        *self.down() = Some(why.to_string());
        *self.store.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Main is open: the connection is made at the next use.
    pub(crate) fn set_up(&self) {
        *self.down() = None;
    }

    /// Some thread holds the connection now (test hook).
    pub(crate) fn held(&self) -> bool {
        matches!(
            self.store.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }

    /// The connection, or `DataUnavailable`.
    pub(crate) fn get(&self) -> Result<AuxGuard<'_>, EngineError> {
        AUX_GETS.with(|c| c.set(c.get() + 1));
        if let Some(why) = self.down().clone() {
            return Err(EngineError::DataUnavailable(why));
        }
        let mut guard = self.store.lock().unwrap_or_else(|e| e.into_inner());
        // `set_down` may have run between the check and the lock: it has
        // closed the connection, and a new one must not be made now.
        if let Some(why) = self.down().clone() {
            return Err(EngineError::DataUnavailable(why));
        }
        if guard.is_none() {
            let mut store = Store::open_existing(&self.path, AUX_BUSY)?;
            if self.limited {
                store.limit_reads()?;
            }
            *guard = Some(store);
        }
        Ok(AuxGuard(guard))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_slot_gives_its_message() {
        let mut slot = DataSlot::Unavailable(DataStoreError {
            message: "Marks, routes and tracks could not be opened: x.".into(),
            can_start_new: true,
            cause: DataStoreCause::Damaged,
        });
        match slot.store() {
            Err(EngineError::DataUnavailable(m)) => {
                assert_eq!(m, "Marks, routes and tracks could not be opened: x.");
            }
            _ => panic!("expected DataUnavailable"),
        }
    }

    fn dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn open_main_creates_a_missing_file() {
        let d = dir();
        let p = d.path().join("dhruva.sqlite");
        match open_main(&p) {
            MainOpen::Open { created, .. } => assert!(created),
            MainOpen::Down(e) => panic!("{}", e.message),
        }
        match open_main(&p) {
            MainOpen::Open { created, .. } => assert!(!created),
            MainOpen::Down(e) => panic!("{}", e.message),
        }
    }

    #[test]
    fn open_main_leaves_a_damaged_file_as_it_is() {
        let d = dir();
        let p = d.path().join("dhruva.sqlite");
        let junk: Vec<u8> = (0..5_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        std::fs::write(&p, &junk).unwrap();
        let MainOpen::Down(e) = open_main(&p) else {
            panic!("a damaged file opened");
        };
        assert!(e.can_start_new);
        assert_eq!(e.cause, DataStoreCause::Damaged);
        assert!(
            e.message
                .starts_with("Marks, routes and tracks could not be opened: ")
        );
        assert!(e.message.ends_with(". The file has not been changed."));
        assert_eq!(std::fs::read(&p).unwrap(), junk);
    }

    #[test]
    fn a_newer_file_is_down_for_another_cause() {
        let d = dir();
        let p = d.path().join("dhruva.sqlite");
        drop(Store::open(&p).unwrap());
        let c = Connection::open(&p).unwrap();
        c.pragma_update(None, "user_version", 999).unwrap();
        drop(c);
        let MainOpen::Down(e) = open_main(&p) else {
            panic!("a newer file opened");
        };
        assert_eq!(e.cause, DataStoreCause::Other);
        assert!(!e.can_start_new);
    }

    #[test]
    fn aux_never_opens_a_connection_once_down() {
        let d = dir();
        let p = d.path().join("dhruva.sqlite");
        drop(Store::open(&p).unwrap());
        let aux = std::sync::Arc::new(Aux::new(p, "not yet"));
        aux.set_up();
        // Hold the connection lock, so a caller passes the first check and
        // waits at the lock; main then goes down before it gets the lock.
        let held = aux.store.lock().unwrap();
        let a = aux.clone();
        let getter = std::thread::spawn(move || a.get().map(|_| ()));
        std::thread::sleep(Duration::from_millis(200));
        *aux.down() = Some("gone".to_string());
        drop(held);
        let got = getter.join().unwrap();
        assert!(
            matches!(&got, Err(EngineError::DataUnavailable(m)) if m == "gone"),
            "{got:?}"
        );
        assert!(aux.store.lock().unwrap().is_none());
    }

    #[test]
    fn a_probe_blocked_by_a_lock_says_locked_quickly() {
        // A file in rollback-journal mode with an exclusive lock held
        // blocks even a reader.
        let d = dir();
        let p = d.path().join("dhruva.sqlite");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch(
                "PRAGMA journal_mode=DELETE; CREATE TABLE t (x); INSERT INTO t VALUES (1);",
            )
            .unwrap();
        }
        let holder = Connection::open(&p).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let t = std::time::Instant::now();
        let MainOpen::Down(e) = open_main(&p) else {
            panic!("a locked file opened");
        };
        assert!(!e.can_start_new, "a locked file is never replaced");
        assert_eq!(e.cause, DataStoreCause::InUse);
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        holder.execute_batch("ROLLBACK").unwrap();
    }

    #[test]
    fn aux_refuses_while_down_and_opens_when_up() {
        let d = dir();
        let p = d.path().join("dhruva.sqlite");
        drop(Store::open(&p).unwrap());
        let aux = Aux::new(p, "not yet");
        assert!(matches!(aux.get(), Err(EngineError::DataUnavailable(m)) if m == "not yet"));
        aux.set_up();
        assert!(aux.get().unwrap().list_waypoints().unwrap().is_empty());
        aux.set_down("gone");
        assert!(matches!(aux.get(), Err(EngineError::DataUnavailable(m)) if m == "gone"));
    }
}
