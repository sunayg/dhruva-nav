// SPDX-License-Identifier: GPL-3.0-or-later

//! `plugins.sqlite`: what the engine keeps about installed plugins.
//!
//! Its own file and its own connection behind its own `Mutex`, never the
//! engine's `core` lock (the anchor watch uses that one). The file is not
//! trusted: every value read back is checked, and a bad row is an error
//! (or is skipped by `list`), never a panic.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use dhruva_plugin_protocol::Permission;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, TransactionBehavior, params};

use crate::error::EngineError;

type Result<T> = std::result::Result<T, EngineError>;

/// Schema version stored in `PRAGMA user_version`.
pub(super) const SCHEMA_VERSION: i64 = 3;

/// Strikes kept per plugin (older ones are dropped; the rule only needs
/// the last few minutes).
const MAX_STRIKES: i64 = 64;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a read-only open waits for a lock.
const READ_ONLY_BUSY: Duration = Duration::from_millis(250);

/// A path in a `file:` URI.
fn uri_path(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/._-".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

const SCHEMA_V1: &str = "
CREATE TABLE plugins (
    id             TEXT PRIMARY KEY NOT NULL,
    version        TEXT NOT NULL,
    sha256         BLOB NOT NULL,
    key            BLOB,
    source         TEXT NOT NULL,
    on_            INTEGER NOT NULL,
    granted        TEXT NOT NULL,
    revoked        TEXT NOT NULL,
    memory_bytes   INTEGER NOT NULL,
    storage_bytes  INTEGER NOT NULL,
    licence        TEXT NOT NULL,
    host           TEXT NOT NULL,
    notices_muted  INTEGER NOT NULL
);
CREATE TABLE trusted_keys (
    id  TEXT PRIMARY KEY NOT NULL,
    key BLOB NOT NULL
);
CREATE TABLE plugin_settings (
    id   TEXT PRIMARY KEY NOT NULL,
    json TEXT NOT NULL
);
CREATE TABLE layer_prefs (
    plugin  TEXT NOT NULL,
    layer   TEXT NOT NULL,
    on_     INTEGER NOT NULL,
    opacity REAL NOT NULL,
    PRIMARY KEY (plugin, layer)
);
CREATE TABLE strikes (
    seq   INTEGER PRIMARY KEY AUTOINCREMENT,
    id    TEXT NOT NULL,
    at_ms INTEGER NOT NULL
);
CREATE INDEX idx_strikes_id ON strikes (id, seq);
CREATE TABLE flags (
    name  TEXT PRIMARY KEY NOT NULL,
    value INTEGER NOT NULL
);
";

/// What version 2 adds: the user's choice for each field layer (weather
/// plan, Task B3). `layer` is the engine's id of the field layer, `look`
/// the name of the look.
const SCHEMA_V2: &str = "
CREATE TABLE field_layer_prefs (
    plugin TEXT NOT NULL,
    layer  TEXT NOT NULL,
    on_    INTEGER NOT NULL,
    look   TEXT NOT NULL,
    PRIMARY KEY (plugin, layer)
);
";

/// What version 3 changes: the choice for a field layer is kept for the
/// plugin, the model (the field's `source`), quantity and level, not for
/// one dataset, so a new download of the same thing (a new dataset id) is
/// shown as the last one was, and two models keep their own choices. The
/// rows are as many as the things a plugin publishes, not its downloads.
/// A row with an empty `source` came from version 2, which had no model:
/// it stands for any model of the plugin that has no row of its own.
const SCHEMA_V3: &str = "
CREATE TABLE field_choices (
    plugin   TEXT NOT NULL,
    source   TEXT NOT NULL,
    quantity TEXT NOT NULL,
    level    TEXT NOT NULL,
    on_      INTEGER NOT NULL,
    look     TEXT NOT NULL,
    PRIMARY KEY (plugin, source, quantity, level)
);
";

/// Marks that a plugin was once granted Position or Routes. It may remember
/// what it read, so revoking, or an update that asks for less, clears
/// neither; only removing the plugin does.
///
/// A side table, made at every open, not a new schema version: a Dhruva from
/// before it still opens the database, so going back a version keeps the
/// plugins on. That one neither writes nor removes marks, so each open marks
/// from what is granted now (a revoked permission is still in `granted`). A
/// mark left over from a plugin it removed only holds an AI app to more.
/// A version older than this kept no record: what one of its updates took
/// away is not known.
const SCHEMA_MARKS: &str = "
CREATE TABLE IF NOT EXISTS plugin_marks (
    id       TEXT PRIMARY KEY NOT NULL,
    position INTEGER NOT NULL,
    routes   INTEGER NOT NULL
);
INSERT INTO plugin_marks (id, position, routes)
    SELECT id,
        instr(',' || granted || ',', ',position,') > 0,
        instr(',' || granted || ',', ',routes_read,') > 0
    FROM plugins WHERE true
    ON CONFLICT(id) DO UPDATE SET
        position = position OR excluded.position,
        routes = routes OR excluded.routes;
";

/// Only a copy of the plugins has this: it takes the permission away, so
/// this says whether the plugin has Network in Dhruva.
const SCHEMA_COPY_FACTS: &str = "
CREATE TABLE IF NOT EXISTS copy_facts (
    id      TEXT PRIMARY KEY NOT NULL,
    network INTEGER NOT NULL
);
";

fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    let found = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Move the version 2 choices (by layer id: `publisher/dataset/quantity/
/// level`) to version 3. Several datasets of one thing become one choice:
/// the latest made (`INSERT OR REPLACE` gave it the highest rowid). A row
/// whose id does not parse is dropped.
fn migrate_field_choices(tx: &rusqlite::Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(SCHEMA_V3)?;
    let rows: Vec<(String, String, i64, String)> = {
        let mut stmt =
            tx.prepare("SELECT plugin, layer, on_, look FROM field_layer_prefs ORDER BY rowid")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.filter_map(|r| r.ok()).collect()
    };
    for (plugin, layer, on, look) in rows {
        // The quantity and the level are the last two parts; a dataset id
        // has no '/' but the publisher's part is not trusted either.
        let mut parts = layer.rsplit('/');
        let (Some(level), Some(quantity), Some(_)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        tx.execute(
            "INSERT OR REPLACE INTO field_choices (plugin, source, quantity, level, on_, look) \
             VALUES (?1, '', ?2, ?3, ?4, ?5)",
            params![plugin, quantity, level, on != 0, look],
        )?;
    }
    tx.execute_batch("DROP TABLE field_layer_prefs;")?;
    Ok(())
}

/// Where a plugin came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallSource {
    /// Shipped with the app.
    Bundled,
    /// A file the user picked.
    File,
    /// A download the user asked for.
    Url,
}

impl InstallSource {
    fn as_str(self) -> &'static str {
        match self {
            InstallSource::Bundled => "bundled",
            InstallSource::File => "file",
            InstallSource::Url => "url",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "bundled" => Some(InstallSource::Bundled),
            "file" => Some(InstallSource::File),
            "url" => Some(InstallSource::Url),
            _ => None,
        }
    }
}

/// Which host process runs the plugin (spec §6.1, §11.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HostKind {
    /// The host for plugins under GPL-compatible licences.
    Gpl,
    /// The second host, for all other licences.
    Other,
}

impl HostKind {
    fn as_str(self) -> &'static str {
        match self {
            HostKind::Gpl => "gpl",
            HostKind::Other => "other",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "gpl" => Some(HostKind::Gpl),
            "other" => Some(HostKind::Other),
            _ => None,
        }
    }
}

fn perm_str(p: Permission) -> &'static str {
    match p {
        Permission::Position => "position",
        Permission::RoutesRead => "routes_read",
        Permission::Notices => "notices",
        Permission::Propose => "propose",
        Permission::Files => "files",
        Permission::Network => "network",
        Permission::FieldsRead => "fields_read",
        Permission::ChartQuery => "chart_query",
    }
}

fn perm_parse(s: &str) -> Option<Permission> {
    Some(match s {
        "position" => Permission::Position,
        "routes_read" => Permission::RoutesRead,
        "notices" => Permission::Notices,
        "propose" => Permission::Propose,
        "files" => Permission::Files,
        "network" => Permission::Network,
        "fields_read" => Permission::FieldsRead,
        "chart_query" => Permission::ChartQuery,
        _ => return None,
    })
}

fn perms_to_text(list: &[Permission]) -> String {
    list.iter()
        .map(|p| perm_str(*p))
        .collect::<Vec<_>>()
        .join(",")
}

fn perms_from_text(s: &str) -> std::result::Result<Vec<Permission>, String> {
    if s.is_empty() {
        return Ok(Vec::new());
    }
    s.split(',')
        .map(|t| perm_parse(t).ok_or_else(|| format!("unknown permission {t:?}")))
        .collect()
}

/// One installed plugin.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledPlugin {
    pub id: String,
    pub version: String,
    pub sha256: [u8; 32],
    /// The author key the package was signed with, if signed.
    pub key: Option<[u8; 32]>,
    pub source: InstallSource,
    pub on: bool,
    pub granted: Vec<Permission>,
    pub revoked: Vec<Permission>,
    pub memory_bytes: u64,
    pub storage_bytes: u64,
    pub licence: String,
    pub host: HostKind,
    pub notices_muted: bool,
}

/// What the user chose for one plugin layer. Default: on, full opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerPref {
    pub on: bool,
    pub opacity: f32,
}

impl Default for LayerPref {
    fn default() -> Self {
        LayerPref {
            on: true,
            opacity: 1.0,
        }
    }
}

/// What a plugin was ever granted that it may remember.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EverGranted {
    pub position: bool,
    pub routes: bool,
}

/// The plugin store. `Send + Sync`; every call takes the store's own lock.
#[derive(Debug)]
pub struct PluginStore {
    conn: Mutex<Connection>,
}

fn bad(msg: impl Into<String>) -> EngineError {
    EngineError::Store(msg.into())
}

fn blob32(v: &[u8], what: &str) -> Result<[u8; 32]> {
    <[u8; 32]>::try_from(v).map_err(|_| bad(format!("{what} is {} bytes, not 32", v.len())))
}

fn to_u64(v: i64, what: &str) -> Result<u64> {
    u64::try_from(v).map_err(|_| bad(format!("{what} is negative")))
}

fn to_i64(v: u64, what: &str) -> Result<i64> {
    i64::try_from(v).map_err(|_| EngineError::InvalidInput(format!("{what} is too large")))
}

const PLUGIN_COLS: &str = "id, version, sha256, key, source, on_, granted, revoked, \
     memory_bytes, storage_bytes, licence, host, notices_muted";

/// Raw values of one row, checked afterwards (the file is not trusted).
struct RawRow {
    id: String,
    version: String,
    sha256: Vec<u8>,
    key: Option<Vec<u8>>,
    source: String,
    on: i64,
    granted: String,
    revoked: String,
    memory_bytes: i64,
    storage_bytes: i64,
    licence: String,
    host: String,
    notices_muted: i64,
}

fn raw_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        id: r.get(0)?,
        version: r.get(1)?,
        sha256: r.get(2)?,
        key: r.get(3)?,
        source: r.get(4)?,
        on: r.get(5)?,
        granted: r.get(6)?,
        revoked: r.get(7)?,
        memory_bytes: r.get(8)?,
        storage_bytes: r.get(9)?,
        licence: r.get(10)?,
        host: r.get(11)?,
        notices_muted: r.get(12)?,
    })
}

impl RawRow {
    fn check(self) -> Result<InstalledPlugin> {
        let id = self.id;
        let ctx = |e: EngineError| bad(format!("plugin {id:?}: {e}"));
        let sha256 = blob32(&self.sha256, "sha256").map_err(ctx)?;
        let key = match &self.key {
            Some(k) => Some(blob32(k, "key").map_err(ctx)?),
            None => None,
        };
        let source = InstallSource::parse(&self.source)
            .ok_or_else(|| bad(format!("plugin {id:?}: unknown source {:?}", self.source)))?;
        let host = HostKind::parse(&self.host)
            .ok_or_else(|| bad(format!("plugin {id:?}: unknown host {:?}", self.host)))?;
        let granted =
            perms_from_text(&self.granted).map_err(|e| bad(format!("plugin {id:?}: {e}")))?;
        let revoked =
            perms_from_text(&self.revoked).map_err(|e| bad(format!("plugin {id:?}: {e}")))?;
        let memory_bytes = to_u64(self.memory_bytes, "memory_bytes").map_err(ctx)?;
        let storage_bytes = to_u64(self.storage_bytes, "storage_bytes").map_err(ctx)?;
        Ok(InstalledPlugin {
            id: id.clone(),
            version: self.version,
            sha256,
            key,
            source,
            on: self.on != 0,
            granted,
            revoked,
            memory_bytes,
            storage_bytes,
            licence: self.licence,
            host,
            notices_muted: self.notices_muted != 0,
        })
    }
}

impl PluginStore {
    /// Open or create `<dir>/plugins.sqlite`, migrating the schema. A file
    /// that is not a database, or is from a newer app, is an `Err`.
    pub fn open(dir: &Path) -> Result<Self> {
        let conn = Connection::open(dir.join("plugins.sqlite"))?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // Reading the header is where a non-SQLite file first fails.
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(bad(format!(
                "could not enable WAL (journal mode is {mode})"
            )));
        }
        conn.pragma_update(None, "synchronous", "FULL")?;
        let mut conn = conn;
        {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if version > SCHEMA_VERSION {
                return Err(bad(format!(
                    "plugin database schema version {version} is newer than this app supports ({SCHEMA_VERSION})"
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
            if version < 3 {
                migrate_field_choices(&tx)?;
                tx.pragma_update(None, "user_version", 3)?;
            }
            tx.execute_batch(SCHEMA_MARKS)?;
            tx.commit()?;
        }
        Ok(PluginStore {
            conn: Mutex::new(conn),
        })
    }

    /// Open Dhruva's `<dir>/plugins.sqlite` for one short read, from a
    /// program that must not change it: never creates, migrates or switches
    /// to WAL, and refuses another schema version. Every read sees the file
    /// as it was at the open, so drop the store as soon as the read is done.
    pub fn open_read_only(dir: &Path) -> Result<Self> {
        let (store, version) = Self::open_as_it_is(dir)?;
        if version != SCHEMA_VERSION {
            return Err(EngineError::DataUnavailable(format!(
                "plugin database schema version {version}, not {SCHEMA_VERSION}"
            )));
        }
        Ok(store)
    }

    /// As [`open_read_only`](Self::open_read_only), with any schema version:
    /// the store and the file's version.
    pub(crate) fn open_as_it_is(dir: &Path) -> Result<(Self, i64)> {
        let path = dir.join("plugins.sqlite");
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let begin = |conn: Connection| -> rusqlite::Result<(Connection, i64)> {
            conn.busy_timeout(READ_ONLY_BUSY)?;
            // Ends when the connection closes.
            conn.execute_batch("BEGIN")?;
            let version = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            Ok((conn, version))
        };
        let (conn, version) = match Connection::open_with_flags(&path, flags).and_then(begin) {
            Ok(ok) => ok,
            // A folder that may not be written, after a clean close: there is
            // no `-wal` to read and none can be made. The file is whole. Not
            // for any other error: a locked file may be half written.
            Err(e) => {
                let closed = matches!(
                    e.sqlite_error_code(),
                    Some(ErrorCode::CannotOpen | ErrorCode::ReadOnly)
                );
                if !closed || dir.join("plugins.sqlite-wal").exists() {
                    return Err(e.into());
                }
                let uri = format!("file:{}?immutable=1", uri_path(&path));
                begin(Connection::open_with_flags(
                    uri,
                    flags | OpenFlags::SQLITE_OPEN_URI,
                )?)?
            }
        };
        let store = PluginStore {
            conn: Mutex::new(conn),
        };
        Ok((store, version))
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic elsewhere must not take the store down with it.
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// All installed plugins, by id. A row that fails its checks is
    /// skipped (use `get` to see the error).
    pub fn list(&self) -> Vec<InstalledPlugin> {
        let conn = self.lock();
        let Ok(mut stmt) = conn.prepare(&format!("SELECT {PLUGIN_COLS} FROM plugins ORDER BY id"))
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], raw_row) else {
            return Vec::new();
        };
        rows.filter_map(|r| r.ok())
            .filter_map(|r| r.check().ok())
            .collect()
    }

    /// Like [`list`](Self::list), and also the rows that were skipped:
    /// `(id, why)`. The caller logs each one by id.
    pub fn list_with_errors(&self) -> (Vec<InstalledPlugin>, Vec<(String, String)>) {
        let conn = self.lock();
        let Ok(mut stmt) = conn.prepare(&format!("SELECT {PLUGIN_COLS} FROM plugins ORDER BY id"))
        else {
            return (Vec::new(), Vec::new());
        };
        let Ok(rows) = stmt.query_map([], raw_row) else {
            return (Vec::new(), Vec::new());
        };
        let (mut ok, mut skipped) = (Vec::new(), Vec::new());
        for raw in rows {
            match raw {
                Ok(raw) => {
                    let id = raw.id.clone();
                    match raw.check() {
                        Ok(p) => ok.push(p),
                        Err(e) => skipped.push((id, e.to_string())),
                    }
                }
                // The row itself could not be read (wrong column type).
                Err(e) => skipped.push((String::from("(unreadable row)"), e.to_string())),
            }
        }
        (ok, skipped)
    }

    /// One plugin. A stored row that fails its checks is an `Err`.
    pub fn get(&self, id: &str) -> Result<Option<InstalledPlugin>> {
        let conn = self.lock();
        let raw = conn
            .query_row(
                &format!("SELECT {PLUGIN_COLS} FROM plugins WHERE id = ?1"),
                [id],
                raw_row,
            )
            .optional()?;
        raw.map(RawRow::check).transpose()
    }

    /// Insert or replace a plugin. A grant of Position or Routes is
    /// remembered ([`ever_granted`](Self::ever_granted)).
    pub fn upsert(&self, p: &InstalledPlugin) -> Result<()> {
        let mem = to_i64(p.memory_bytes, "memory_bytes")?;
        let sto = to_i64(p.storage_bytes, "storage_bytes")?;
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            &format!(
                "INSERT OR REPLACE INTO plugins ({PLUGIN_COLS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"
            ),
            params![
                p.id,
                p.version,
                &p.sha256[..],
                p.key.as_ref().map(|k| &k[..]),
                p.source.as_str(),
                p.on,
                perms_to_text(&p.granted),
                perms_to_text(&p.revoked),
                mem,
                sto,
                p.licence,
                p.host.as_str(),
                p.notices_muted,
            ],
        )?;
        tx.execute(
            "INSERT INTO plugin_marks (id, position, routes) VALUES (?1, ?2, ?3) \
             ON CONFLICT(id) DO UPDATE SET position = position OR excluded.position, \
             routes = routes OR excluded.routes",
            params![
                p.id,
                p.granted.contains(&Permission::Position),
                p.granted.contains(&Permission::RoutesRead),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Was the plugin ever granted Position or Routes, since it was
    /// installed? No row: no.
    pub fn ever_granted(&self, id: &str) -> Result<EverGranted> {
        let Some(row) = self.get(id)? else {
            return Ok(EverGranted::default());
        };
        let mut ever = EverGranted {
            position: row.granted.contains(&Permission::Position),
            routes: row.granted.contains(&Permission::RoutesRead),
        };
        // A database not opened for writing since the marks came has none.
        let conn = self.lock();
        if has_table(&conn, "plugin_marks")? {
            let marked: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT position, routes FROM plugin_marks WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((position, routes)) = marked {
                ever.position |= position != 0;
                ever.routes |= routes != 0;
            }
        }
        Ok(ever)
    }

    /// Has the plugin the Network permission? In a copy, has it in Dhruva.
    pub fn has_network(&self, id: &str) -> Result<bool> {
        {
            let conn = self.lock();
            if has_table(&conn, "copy_facts")? {
                let fact: Option<i64> = conn
                    .query_row("SELECT network FROM copy_facts WHERE id = ?1", [id], |r| {
                        r.get(0)
                    })
                    .optional()?;
                if let Some(fact) = fact {
                    return Ok(fact != 0);
                }
            }
        }
        Ok(self.get(id)?.is_some_and(|p| {
            p.granted.contains(&Permission::Network) && !p.revoked.contains(&Permission::Network)
        }))
    }

    /// Set what Dhruva's own row says about a plugin, beside the row of its
    /// copy.
    pub(crate) fn set_facts(&self, id: &str, ever: EverGranted, network: bool) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(SCHEMA_COPY_FACTS)?;
        tx.execute(
            "INSERT OR REPLACE INTO plugin_marks (id, position, routes) VALUES (?1, ?2, ?3)",
            params![id, ever.position, ever.routes],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO copy_facts (id, network) VALUES (?1, ?2)",
            params![id, network],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Forget a plugin, its settings, layer choices and strikes. The
    /// trusted author key stays, so reinstalling does not reset trust.
    pub fn remove(&self, id: &str) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM plugins WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM plugin_settings WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM layer_prefs WHERE plugin = ?1", [id])?;
        tx.execute("DELETE FROM field_choices WHERE plugin = ?1", [id])?;
        tx.execute("DELETE FROM strikes WHERE id = ?1", [id])?;
        tx.execute("DELETE FROM plugin_marks WHERE id = ?1", [id])?;
        if has_table(&tx, "copy_facts")? {
            tx.execute("DELETE FROM copy_facts WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The author key trusted for this plugin id. A wrong-length stored
    /// key counts as none.
    pub fn trusted_key(&self, id: &str) -> Option<[u8; 32]> {
        let conn = self.lock();
        let v: Option<Vec<u8>> = conn
            .query_row("SELECT key FROM trusted_keys WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
            .ok()
            .flatten();
        v.and_then(|v| <[u8; 32]>::try_from(v.as_slice()).ok())
    }

    /// Like [`trusted_key`](Self::trusted_key), but a database error or a
    /// stored key of the wrong length is an `Err`, not "no key". Trust
    /// decisions use this one so a damaged store never reads as "new".
    pub fn trusted_key_checked(&self, id: &str) -> Result<Option<[u8; 32]>> {
        let conn = self.lock();
        let v: Option<Vec<u8>> = conn
            .query_row("SELECT key FROM trusted_keys WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        v.map(|v| blob32(&v, "trusted key")).transpose()
    }

    pub fn set_trusted_key(&self, id: &str, key: [u8; 32]) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO trusted_keys (id, key) VALUES (?1, ?2)",
            params![id, &key[..]],
        )?;
        Ok(())
    }

    /// The plugin's settings, as stored JSON text.
    pub fn settings(&self, id: &str) -> Option<String> {
        self.lock()
            .query_row(
                "SELECT json FROM plugin_settings WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Like [`settings`](Self::settings), but a database error or a value
    /// that is not text is an `Err`, not "no settings".
    pub(crate) fn settings_checked(&self, id: &str) -> Result<Option<String>> {
        Ok(self
            .lock()
            .query_row(
                "SELECT json FROM plugin_settings WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_settings(&self, id: &str, json: &str) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO plugin_settings (id, json) VALUES (?1, ?2)",
            params![id, json],
        )?;
        Ok(())
    }

    /// The user's choice for a layer; on at full opacity when none, or
    /// when the stored value is unusable.
    pub fn layer_pref(&self, plugin: &str, layer: &str) -> LayerPref {
        let row: Option<(i64, f64)> = self
            .lock()
            .query_row(
                "SELECT on_, opacity FROM layer_prefs WHERE plugin = ?1 AND layer = ?2",
                params![plugin, layer],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        match row {
            Some((on, op)) if op.is_finite() && (0.0..=1.0).contains(&op) => LayerPref {
                on: on != 0,
                opacity: op as f32,
            },
            _ => LayerPref::default(),
        }
    }

    pub fn set_layer_pref(&self, plugin: &str, layer: &str, pref: LayerPref) -> Result<()> {
        if !pref.opacity.is_finite() || !(0.0..=1.0).contains(&pref.opacity) {
            return Err(EngineError::InvalidInput(
                "opacity must be between 0 and 1".into(),
            ));
        }
        self.lock().execute(
            "INSERT OR REPLACE INTO layer_prefs (plugin, layer, on_, opacity) \
             VALUES (?1, ?2, ?3, ?4)",
            params![plugin, layer, pref.on, f64::from(pref.opacity)],
        )?;
        Ok(())
    }

    /// The user's choice for the field layer of `plugin` with this model
    /// (`source`), quantity and level (any dataset: a new download keeps
    /// it): on or off, and the name of the look. `None` when nothing was
    /// chosen. A row from version 2 (no model) answers for a model with no
    /// row of its own. The names are the engine's
    /// (`field_render::choice_key`).
    pub fn field_choice(
        &self,
        plugin: &str,
        source: &str,
        quantity: &str,
        level: &str,
    ) -> Option<(bool, String)> {
        self.lock()
            .query_row(
                "SELECT on_, look FROM field_choices \
                 WHERE plugin = ?1 AND source IN (?2, '') AND quantity = ?3 AND level = ?4 \
                 ORDER BY source = '' LIMIT 1",
                params![plugin, source, quantity, level],
                |r| Ok((r.get::<_, i64>(0)? != 0, r.get::<_, String>(1)?)),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_field_choice(
        &self,
        plugin: &str,
        source: &str,
        quantity: &str,
        level: &str,
        on: bool,
        look: &str,
    ) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO field_choices (plugin, source, quantity, level, on_, look) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![plugin, source, quantity, level, on, look],
        )?;
        Ok(())
    }

    /// Strike times (ms), oldest first.
    pub fn strikes(&self, id: &str) -> Vec<i64> {
        let conn = self.lock();
        let Ok(mut stmt) = conn.prepare("SELECT at_ms FROM strikes WHERE id = ?1 ORDER BY seq")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([id], |r| r.get::<_, i64>(0)) else {
            return Vec::new();
        };
        rows.filter_map(|r| r.ok()).collect()
    }

    /// Record a strike. Only the newest 64 per plugin are kept.
    pub fn add_strike(&self, id: &str, at_ms: i64) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO strikes (id, at_ms) VALUES (?1, ?2)",
            params![id, at_ms],
        )?;
        tx.execute(
            "DELETE FROM strikes WHERE id = ?1 AND seq NOT IN \
             (SELECT seq FROM strikes WHERE id = ?1 ORDER BY seq DESC LIMIT ?2)",
            params![id, MAX_STRIKES],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn clear_strikes(&self, id: &str) -> Result<()> {
        self.lock()
            .execute("DELETE FROM strikes WHERE id = ?1", [id])?;
        Ok(())
    }

    fn flag(&self, name: &str) -> bool {
        // Unreadable means off: plugins are optional, so fail closed.
        self.lock()
            .query_row("SELECT value FROM flags WHERE name = ?1", [name], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .map(|v| v.is_none_or(|v| v != 0))
            .unwrap_or(false)
    }

    fn set_flag(&self, name: &str, on: bool) -> Result<()> {
        self.lock().execute(
            "INSERT OR REPLACE INTO flags (name, value) VALUES (?1, ?2)",
            params![name, on],
        )?;
        Ok(())
    }

    /// The "Plugins" master switch. On by default.
    pub fn master_on(&self) -> bool {
        self.flag("master")
    }

    pub fn set_master_on(&self, on: bool) -> Result<()> {
        self.set_flag("master", on)
    }

    /// "Plugins may use the internet". On by default.
    pub fn internet_on(&self) -> bool {
        self.flag("internet")
    }

    pub fn set_internet_on(&self, on: bool) -> Result<()> {
        self.set_flag("internet", on)
    }
}
