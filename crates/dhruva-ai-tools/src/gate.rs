// SPDX-License-Identifier: GPL-3.0-or-later

//! The gate's list: which AI apps were let in, what each may use, and their
//! keys. Anything unexpected means "not let in".
//!
//! Dhruva keeps only the SHA-256 of a key. The key itself stays in the MCP
//! server's folder and is never printed or sent.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use rustix::fs::{FlockOperation, OFlags, flock};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use unicode_normalization::char::is_combining_mark;
use uuid::Uuid;

const LIST_FILE: &str = "connected_apps.json";
const DAMAGED_FILE: &str = "connected_apps.json.damaged";
const TEMP_FILE: &str = "connected_apps.json.tmp";
const LOCK_FILE: &str = "connected_apps.lock";
const KEY_LOCK_FILE: &str = ".lock";
/// The longest wait for another process to let go of a lock.
const LOCK_TIME: Duration = Duration::from_secs(2);
const LIST_VERSION: u32 = 1;
/// A longer list is not read, so it is never written either.
const MAX_LIST_BYTES: usize = 256 * 1024;
const MAX_NAME_CHARS: usize = 40;
/// The most plugins switched on for one app.
const MAX_PLUGINS: usize = 64;
/// More stacked on one letter would be drawn over the lines around it.
const MAX_MARKS: usize = 2;

#[derive(Debug, thiserror::Error)]
pub enum GateError {
    #[error("The list of connected apps is damaged. No app is let in.")]
    Damaged,
    #[error("The list of connected apps is full. Remove an app first.")]
    TooMany,
    #[error("Too many plugins are switched on for this app. Switch one off first.")]
    TooManyPlugins,
    #[error("That app is not in the list.")]
    NoSuchApp,
    #[error("That is not a key hash.")]
    BadKeyHash,
    #[error("That key is already listed for another way in.")]
    OtherWayIn,
    #[error("These choices changed in another window. Look again, then change them.")]
    Changed,
    #[error("Another program is using the connected apps files. Try again.")]
    InUse,
    #[error("Another Dhruva window has this open.")]
    AnotherWindow,
    #[error("Connecting has closed. Tap Connect an AI app again.")]
    Shut,
    #[error("That request is no longer waiting.")]
    NoRequest,
    #[error("{0}")]
    Io(#[from] io::Error),
}

impl From<Errno> for GateError {
    fn from(e: Errno) -> GateError {
        GateError::Io(e.into())
    }
}

/// What an app may use beyond charts, tides and weather. Off at first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allow {
    pub routes: bool,
    pub position: bool,
}

/// A plugin a person switched on for one app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginGrant {
    pub id: String,
    /// The plugin's signing key; `None` for one that is not signed.
    pub key: Option<String>,
    /// Whether it could use the internet when it was switched on, for the
    /// page to say.
    #[serde(default)]
    pub network: bool,
}

/// Which way an app comes in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    /// On this computer, with a key the MCP server made.
    #[default]
    Computer,
    /// On another device, over the VPN, with a key Dhruva made.
    Vpn,
}

/// One let-in app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppGrant {
    pub id: Uuid,
    pub name: String,
    pub key_sha256: String,
    pub allow: Allow,
    pub added: DateTime<Utc>,
    /// A list from before the VPN has none: those apps are on this computer.
    #[serde(default)]
    pub via: Via,
    /// The plugins it may use. A list from before there were switches has
    /// none, and so has one an older Dhruva wrote again.
    #[serde(default)]
    pub plugins: Vec<PluginGrant>,
}

impl AppGrant {
    /// Whether the plugin `id` signed with `key` is on for this app, and
    /// the app may read the private things the plugin was ever granted.
    pub fn may_use(
        &self,
        id: &str,
        key: Option<&str>,
        needs_position: bool,
        needs_routes: bool,
    ) -> bool {
        self.plugins
            .iter()
            .any(|p| p.id == id && p.key.as_deref() == key)
            && (!needs_position || self.allow.position)
            && (!needs_routes || self.allow.routes)
    }
}

#[derive(Serialize, Deserialize)]
struct ListFile {
    v: u32,
    apps: Vec<AppGrant>,
}

/// The list of let-in apps, in Dhruva's data folder.
#[derive(Debug, Clone)]
pub struct Grants {
    path: PathBuf,
}

impl Grants {
    pub fn at(folder: &Path) -> Grants {
        Grants {
            path: folder.join(LIST_FILE),
        }
    }

    /// Every let-in app. A missing list is an empty one.
    pub fn list(&self) -> Result<Vec<AppGrant>, GateError> {
        // Not following a link, and not waiting on a pipe put there.
        let opened = OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(&self.path);
        let file = match opened {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) if e.raw_os_error() == Some(Errno::LOOP.raw_os_error()) => {
                return Err(GateError::Damaged);
            }
            Err(e) => return Err(e.into()),
        };
        let meta = file.metadata()?;
        if !meta.is_file() || !is_private(&meta) {
            return Err(GateError::Damaged);
        }
        let mut bytes = Vec::new();
        file.take(MAX_LIST_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_LIST_BYTES {
            return Err(GateError::Damaged);
        }
        let list: ListFile = serde_json::from_slice(&bytes).map_err(|_| GateError::Damaged)?;
        if list.v != LIST_VERSION {
            return Err(GateError::Damaged);
        }
        for (i, app) in list.apps.iter().enumerate() {
            let twice = list.apps[..i]
                .iter()
                .any(|a| a.id == app.id || a.key_sha256 == app.key_sha256);
            if twice || !is_key_hash(&app.key_sha256) {
                return Err(GateError::Damaged);
            }
        }
        Ok(list.apps)
    }

    /// The app on this computer that holds `key`, if it was let in. Any
    /// error: `None`.
    pub fn find(&self, key: &AppKey) -> Option<AppGrant> {
        self.holder(&key.sha256(), Via::Computer)
    }

    /// The app on another device whose key has this hash, if it was let in.
    /// Any error: `None`.
    pub fn find_vpn(&self, key_sha256: &str) -> Option<AppGrant> {
        self.holder(key_sha256, Via::Vpn)
    }

    fn holder(&self, key_sha256: &str, via: Via) -> Option<AppGrant> {
        // Digests are compared, so timing tells nothing about a key.
        self.list()
            .ok()?
            .into_iter()
            .find(|a| a.via == via && a.key_sha256 == key_sha256)
    }

    /// Let an app on this computer in. A listed key keeps its id and gets the
    /// new name and choices. A damaged list is set aside and a new one begun.
    pub fn add(&self, name: &str, key_sha256: &str, allow: Allow) -> Result<AppGrant, GateError> {
        self.put(name, key_sha256, allow, Via::Computer)
    }

    /// The same for an app on another device.
    pub fn add_vpn(
        &self,
        name: &str,
        key_sha256: &str,
        allow: Allow,
    ) -> Result<AppGrant, GateError> {
        self.put(name, key_sha256, allow, Via::Vpn)
    }

    fn put(
        &self,
        name: &str,
        key_sha256: &str,
        allow: Allow,
        via: Via,
    ) -> Result<AppGrant, GateError> {
        if !is_key_hash(key_sha256) {
            return Err(GateError::BadKeyHash);
        }
        let _lock = self.lock()?;
        let mut apps = match self.list() {
            Ok(apps) => apps,
            Err(GateError::Damaged) => {
                let kept = self.path.with_file_name(DAMAGED_FILE);
                fs::rename(&self.path, kept)?;
                Vec::new()
            }
            Err(e) => return Err(e),
        };
        let id = match apps.iter().position(|a| a.key_sha256 == key_sha256) {
            Some(i) if apps[i].via != via => return Err(GateError::OtherWayIn),
            Some(i) => apps.remove(i).id,
            None => Uuid::new_v4(),
        };
        let app = AppGrant {
            id,
            name: clean_name(name),
            key_sha256: key_sha256.to_string(),
            allow,
            added: Utc::now(),
            via,
            // Let in again is a new yes: plugins are switched on again.
            plugins: Vec::new(),
        };
        apps.push(app.clone());
        self.save(apps)?;
        Ok(app)
    }

    /// Change what an app may use from `shown`, what the person was looking
    /// at, to `wanted`. Refused when the list no longer says `shown`.
    pub fn set_allow(&self, id: Uuid, shown: Allow, wanted: Allow) -> Result<(), GateError> {
        let _lock = self.lock()?;
        let mut apps = self.list()?;
        let app = apps.iter_mut().find(|a| a.id == id);
        let app = app.ok_or(GateError::NoSuchApp)?;
        if app.allow != shown {
            return Err(GateError::Changed);
        }
        app.allow = wanted;
        self.save(apps)
    }

    /// Switch `plugin` on or off for the app `app`. `shown` is its list of
    /// plugins as the person saw it: refused when the list no longer says so.
    pub fn set_plugin(
        &self,
        app: Uuid,
        shown: &[PluginGrant],
        plugin: PluginGrant,
        on: bool,
    ) -> Result<(), GateError> {
        let _lock = self.lock()?;
        let mut apps = self.list()?;
        let app = apps.iter_mut().find(|a| a.id == app);
        let app = app.ok_or(GateError::NoSuchApp)?;
        if app.plugins != shown {
            return Err(GateError::Changed);
        }
        app.plugins.retain(|p| p.id != plugin.id);
        if on {
            if app.plugins.len() >= MAX_PLUGINS {
                return Err(GateError::TooManyPlugins);
            }
            app.plugins.push(plugin);
        }
        self.save(apps)
    }

    /// Switch the plugin `id` off for every app: it was removed.
    pub fn forget_plugin(&self, id: &str) -> Result<(), GateError> {
        let _lock = self.lock()?;
        let mut apps = self.list()?;
        let mut changed = false;
        for app in &mut apps {
            let before = app.plugins.len();
            app.plugins.retain(|p| p.id != id);
            changed |= app.plugins.len() != before;
        }
        if changed { self.save(apps) } else { Ok(()) }
    }

    pub fn remove(&self, id: Uuid) -> Result<(), GateError> {
        let _lock = self.lock()?;
        let mut apps = self.list()?;
        let before = apps.len();
        apps.retain(|a| a.id != id);
        if apps.len() == before {
            return Err(GateError::NoSuchApp);
        }
        self.save(apps)
    }

    fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    /// Held over a read and the write after it, so two Dhruva windows don't
    /// lose each other's change. Let go when the file is dropped.
    fn lock(&self) -> Result<File, GateError> {
        make_private_folder(self.folder())?;
        lock_file(&self.folder().join(LOCK_FILE))
    }

    /// Replace the list in one step. Only under [`Grants::lock`].
    fn save(&self, apps: Vec<AppGrant>) -> Result<(), GateError> {
        let list = ListFile {
            v: LIST_VERSION,
            apps,
        };
        let bytes = serde_json::to_vec(&list).map_err(io::Error::from)?;
        if bytes.len() > MAX_LIST_BYTES {
            return Err(GateError::TooMany);
        }
        let temp = self.path.with_file_name(TEMP_FILE);
        match fs::remove_file(&temp) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        replace_file(&temp, &self.path, &bytes)?;
        Ok(())
    }
}

/// An app's secret: 32 random bytes. Never printed.
pub struct AppKey {
    bytes: [u8; 32],
}

impl fmt::Debug for AppKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AppKey(..)")
    }
}

impl AppKey {
    pub fn from_bytes(bytes: [u8; 32]) -> AppKey {
        AppKey { bytes }
    }

    /// The key of the app called `name`, kept under `folder`. Names that show
    /// the same have one key, however many servers run.
    pub fn load_or_make(folder: &Path, name: &str) -> Result<AppKey, GateError> {
        let keys = folder.join("keys");
        make_private_folder(&keys)?;
        let path = keys.join(key_file(name));
        if let Some(bytes) = read_key(&path)? {
            return Ok(AppKey { bytes });
        }
        let _lock = lock_file(&keys.join(KEY_LOCK_FILE))?;
        // Again: another server may have made it while we waited.
        if let Some(bytes) = read_key(&path)? {
            return Ok(AppKey { bytes });
        }
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
        let temp = keys.join(format!(".{}.tmp", Uuid::new_v4()));
        replace_file(&temp, &path, &bytes)?;
        Ok(AppKey { bytes })
    }

    /// Delete the key file of `name` under `folder`, if it holds the key with
    /// the hash `key_sha256`: its app was removed. The key of another app of
    /// that name (one on another device keeps its own) stays.
    pub fn forget(folder: &Path, name: &str, key_sha256: &str) -> Result<(), GateError> {
        let keys = folder.join("keys");
        if !keys.is_dir() {
            return Ok(());
        }
        let path = keys.join(key_file(name));
        let _lock = lock_file(&keys.join(KEY_LOCK_FILE))?;
        match read_key(&path)? {
            Some(bytes) if AppKey { bytes }.sha256() == key_sha256 => {
                fs::remove_file(&path)?;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The hash Dhruva keeps: 64 lowercase hex digits.
    pub fn sha256(&self) -> String {
        hex(&Sha256::digest(self.bytes))
    }
}

fn key_file(name: &str) -> String {
    format!("{}.key", hex(&Sha256::digest(clean_name(name).as_bytes())))
}

/// The key in the file at `path`. `None` when there is no file, or what is
/// there is cut short or could have been read by others: it is to be replaced.
fn read_key(path: &Path) -> io::Result<Option<[u8; 32]>> {
    // Not following a link, and not waiting on a pipe put there.
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path);
    let file = match opened {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if !meta.is_file() || !is_private(&meta) {
        return Ok(None);
    }
    let mut held = Vec::new();
    file.take(33).read_to_end(&mut held)?;
    Ok(held.try_into().ok())
}

/// Put `bytes` at `path` in one step, by way of `temp`, which must not exist.
/// Nothing is ever cut short in place.
pub(crate) fn replace_file(temp: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(temp)?;
    let written = file
        // The umask may have taken bits away.
        .set_permissions(Permissions::from_mode(0o600))
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(temp, path));
    if written.is_err() {
        let _ = fs::remove_file(temp);
        return written;
    }
    // The change is made. A folder that can't be synced must not report it
    // as failed.
    if let Some(folder) = path.parent() {
        let _ = File::open(folder).and_then(|folder| folder.sync_all());
    }
    Ok(())
}

/// The 4 digits a person compares: the first 4 bytes of the key's hash, big
/// endian, modulo 10000.
pub fn code(key_sha256: &str) -> String {
    let first = key_sha256.get(..8).unwrap_or_default();
    let number = u32::from_str_radix(first, 16).unwrap_or_default();
    format!("{:04}", number % 10_000)
}

/// A name fit to show: no control or direction characters, at most two
/// combining marks in a row, at most 40 long.
pub fn clean_name(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c,
                '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
    };
    let mut marks = 0;
    let seen: String = name
        .chars()
        .filter(|c| !hidden(*c))
        .filter(|c| {
            marks = if is_combining_mark(*c) { marks + 1 } else { 0 };
            marks <= MAX_MARKS
        })
        .collect();
    let cut: String = seen.trim().chars().take(MAX_NAME_CHARS).collect();
    if cut.chars().all(is_blank) {
        return "Unnamed app".to_string();
    }
    cut.trim_end().to_string()
}

/// Shows as nothing: space, and the blank and default-ignorable characters
/// that are not taken out, since some have a use inside a name.
fn is_blank(c: char) -> bool {
    c.is_whitespace()
        || matches!(c,
            '\u{034f}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fff8}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// The MCP server's own folder.
pub fn own_dir() -> Option<PathBuf> {
    data_dir_from(env("XDG_DATA_HOME"), env("HOME"), "dhruvad")
}

/// Dhruva's data folder, where the app keeps its files on Linux.
pub fn dhruva_data_dir() -> Option<PathBuf> {
    data_dir_from(env("XDG_DATA_HOME"), env("HOME"), "org.dhruvanav.dhruva")
}

fn env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// The XDG rule: a relative or empty value counts as not set.
fn data_dir_from(xdg: Option<OsString>, home: Option<OsString>, name: &str) -> Option<PathBuf> {
    let absolute = |value: Option<OsString>| value.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = match absolute(xdg) {
        Some(base) => base,
        None => absolute(home)?.join(".local/share"),
    };
    Some(base.join(name))
}

/// Ours, and nobody else can read or write it.
pub(crate) fn is_private(meta: &fs::Metadata) -> bool {
    meta.mode() & 0o077 == 0 && meta.uid() == rustix::process::getuid().as_raw()
}

pub(crate) fn make_private_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// Lock the file at `path` until the result is dropped. Gives up after
/// [`LOCK_TIME`], so a stuck process can't hang this one.
pub(crate) fn lock_file(path: &Path) -> Result<File, GateError> {
    let file = open_lock_file(path)?;
    let until = Instant::now() + LOCK_TIME;
    loop {
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(file),
            Err(Errno::WOULDBLOCK) if Instant::now() < until => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(Errno::WOULDBLOCK) => return Err(GateError::InUse),
            Err(Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}

/// Open a file to `flock`, making it if need be. Its content is left alone.
pub(crate) fn open_lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(OFlags::NOFOLLOW.bits() as i32)
        .open(path)
}

pub(crate) fn is_key_hash(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The bytes written as `text` in hex, or `None` if it is not that.
pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_folders_follow_xdg_and_ignore_relative_values() {
        let dir =
            |xdg: &str, home: &str| data_dir_from(Some(xdg.into()), Some(home.into()), "dhruvad");
        assert_eq!(dir("/x", "/h"), Some("/x/dhruvad".into()));
        assert_eq!(dir("x", "/h"), Some("/h/.local/share/dhruvad".into()));
        assert_eq!(dir("", "/h"), Some("/h/.local/share/dhruvad".into()));
        assert_eq!(dir("", "h"), None);
        assert_eq!(data_dir_from(None, None, "dhruvad"), None);
    }
}
