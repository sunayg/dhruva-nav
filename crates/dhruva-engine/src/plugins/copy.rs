// SPDX-License-Identifier: GPL-3.0-or-later

//! A copy of another Dhruva's installed plugins (AI part 4), for a server
//! that runs them while Dhruva is closed. The other data folder is only
//! read: its `plugins.sqlite` in one short read-only transaction, then plain
//! files. The copy is whole or not at all: the rows and the name, size,
//! inode and change time of every file are compared before and after, and
//! kept beside the copy to tell next time what is unchanged.
//!
//! A copy keeps only the permissions to read forecasts and charts. What the
//! plugin has in Dhruva of the rest is carried as facts, so an AI app is
//! held to them.
//!
//! Nothing here takes `core`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use dhruva_plugin_protocol::Permission;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags};
use serde::{Deserialize, Serialize};

use super::code::{MANIFEST, PackageCode, WASM, sha256_file, valid_folder_id, write_atomic};
use super::package::{MAX_MANIFEST_BYTES, MAX_WASM_BYTES};
use super::storage::{MAX_ENTRIES, MAX_NAME_PARTS};
use super::store::SCHEMA_VERSION;
use super::supervisor::{Cmd, DISK_RESUME_ABOVE};
use super::{EverGranted, InstalledPlugin, PluginManager, PluginState, PluginStore, install, lock};
use crate::engine::Engine;

/// The list kept beside the copy.
const LIST: &str = "plugin-copy.json";
/// How long the hosts have to end.
const REST_WITHIN: Duration = Duration::from_secs(15);
/// How long the copying of the files may take.
const COPY_WITHIN: Duration = Duration::from_secs(60);
/// A file is copied this much at a time, with a look at the time, the stop
/// flag and the free space before each piece.
const PIECE_BYTES: usize = 1 << 20;
/// A file changed this short a time ago may change again without a new
/// change time.
const JUST_CHANGED: Duration = Duration::from_secs(2);

/// The [`CopyError::Failed`] of a database from a newer Dhruva.
pub const NEWER_TEXT: &str =
    "Dhruva is newer than its MCP server. Restart this computer or update.";
/// The [`CopyError::Failed`] of a copy that took over 60 s.
pub const TOO_SLOW_TEXT: &str = "Copying the plugins took too long.";
/// The [`CopyError::Failed`] of a copy ended by
/// [`Engine::plugins_stop_copy`].
pub const STOPPED_TEXT: &str = "Copying the plugins was stopped.";
/// Why a plugin that the copy's own engine struck off is in `skipped`.
const STRUCK_OFF: &str = "it failed too often here and was turned off";

/// What [`Engine::plugins_take_copy`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyReport {
    /// Plugins copied now.
    pub copied: usize,
    /// Plugins that were as the copy has them.
    pub unchanged: usize,
    /// Plugins that are on but not in the copy: id, why.
    pub skipped: Vec<(String, String)>,
    pub taken: DateTime<Utc>,
    /// The hosts were stopped or started: the plugins load again.
    pub restarted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyError {
    /// This engine was not opened with `plugin_copies`.
    NotForCopies,
    /// Dhruva's plugins changed during the copy. There is no copy now.
    Changed,
    NoSpace,
    /// Dhruva's plugin database is of an older version.
    OpenDhruvaOnce,
    Failed(String),
}

impl From<io::Error> for CopyError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::StorageFull {
            CopyError::NoSpace
        } else {
            CopyError::Failed(e.to_string())
        }
    }
}

impl From<crate::error::EngineError> for CopyError {
    fn from(e: crate::error::EngineError) -> Self {
        CopyError::Failed(e.to_string())
    }
}

/// Size, inode and change time of a file.
type Stamp = (u64, u64, i64, i64);

/// One plugin as it is in Dhruva.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Listed {
    /// Its row, what it was ever granted and its settings.
    row: String,
    files: BTreeMap<String, Stamp>,
}

/// The plugins that are on, by id.
type List = BTreeMap<String, Listed>;

/// The list kept beside the copy.
#[derive(Serialize, Deserialize)]
struct Kept {
    list: List,
    /// Listed, but not copied: id, why.
    bad: Vec<(String, String)>,
}

struct Source {
    row: InstalledPlugin,
    ever: EverGranted,
    network: bool,
    settings: Option<String>,
}

/// Dhruva's plugins, read once.
struct Look {
    list: List,
    sources: BTreeMap<String, Source>,
    /// Not to be copied: id, why.
    skipped: Vec<(String, String)>,
}

/// Plugins left out, each with why.
type Skipped = Vec<(String, String)>;

/// The rows of the plugins that are on; none when the master switch is off
/// or there is no database. The database is closed on return.
fn rows(dhruva: &Path) -> Result<(Vec<Source>, Skipped), CopyError> {
    match fs::symlink_metadata(dhruva.join("plugins.sqlite")) {
        Ok(m) if m.is_file() => {}
        Ok(_) => {
            return Err(CopyError::Failed(
                "plugins.sqlite is not a plain file".into(),
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), Vec::new())),
        Err(e) => return Err(e.into()),
    }
    let (store, version) = PluginStore::open_as_it_is(dhruva)?;
    if version > SCHEMA_VERSION {
        return Err(CopyError::Failed(NEWER_TEXT.into()));
    }
    if version < SCHEMA_VERSION {
        return Err(CopyError::OpenDhruvaOnce);
    }
    if !store.master_on() {
        return Ok((Vec::new(), Vec::new()));
    }
    let (list, skipped) = store.list_with_errors();
    let mut out = Vec::new();
    for row in list.into_iter().filter(|r| r.on) {
        out.push(Source {
            ever: store.ever_granted(&row.id)?,
            network: store.has_network(&row.id)?,
            settings: store.settings_checked(&row.id)?,
            row,
        });
    }
    Ok((out, skipped))
}

fn open_at(dir: &OwnedFd, name: &str, flags: OFlags) -> io::Result<OwnedFd> {
    // No link is followed, and a pipe does not block.
    let flags = flags | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    // Reading leaves no trace in Dhruva's folder, where we may ask for that
    // (only the owner of a file may).
    match rustix::fs::openat(dir, name, flags | OFlags::NOATIME, Mode::empty()) {
        Err(rustix::io::Errno::PERM) => Ok(rustix::fs::openat(dir, name, flags, Mode::empty())?),
        other => Ok(other?),
    }
}

/// A folder that is not itself a link.
fn open_dir(path: &Path) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(rustix::fs::open(path, flags, Mode::empty())?)
}

/// A file of a plugin's folder, each part opened from the folder down.
fn open_file(folder: &OwnedFd, name: &str) -> io::Result<fs::File> {
    let mut parts: Vec<&str> = name.split('/').collect();
    let leaf = parts.pop().unwrap_or_default();
    let mut dir = folder.try_clone()?;
    for p in parts {
        dir = open_at(&dir, p, OFlags::DIRECTORY)?;
    }
    let file = fs::File::from(open_at(&dir, leaf, OFlags::empty())?);
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a plain file"));
    }
    Ok(file)
}

/// The walk of one plugin's folder, with its limits.
struct Walk {
    files: BTreeMap<String, Stamp>,
    entries: usize,
    data_bytes: u64,
    storage_bytes: u64,
}

impl Walk {
    /// Look at `name` in `dir`: a plain file is listed as `rel`.
    fn file(&mut self, dir: &OwnedFd, name: &str, rel: String, max: u64) -> Result<u64, String> {
        let st = rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|_| format!("{rel} cannot be read"))?;
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            return Err(format!("{rel} is not a plain file"));
        }
        let size = u64::try_from(st.st_size).unwrap_or(u64::MAX);
        if size > max {
            return Err(format!("{rel} is too large"));
        }
        #[allow(clippy::unnecessary_cast)]
        let stamp = (
            size,
            st.st_ino as u64,
            st.st_ctime as i64,
            st.st_ctime_nsec as i64,
        );
        self.files.insert(rel, stamp);
        Ok(size)
    }

    fn data(&mut self, dir: &OwnedFd, rel: &str, depth: usize) -> Result<(), String> {
        let unreadable = |_| format!("{rel} cannot be read");
        for e in Dir::read_from(dir).map_err(unreadable)? {
            let e = e.map_err(unreadable)?;
            let raw = e.file_name().to_bytes();
            // A `.part` file is a download Dhruva has not finished.
            if raw == b"." || raw == b".." || raw.ends_with(b".part") {
                continue;
            }
            let name = std::str::from_utf8(raw).map_err(|_| format!("a bad name in {rel}"))?;
            let path = format!("{rel}/{name}");
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return Err("it has too many files".into());
            }
            let st = rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)
                .map_err(|_| format!("{path} cannot be read"))?;
            if FileType::from_raw_mode(st.st_mode) == FileType::Directory {
                if depth >= MAX_NAME_PARTS {
                    return Err("its folders are too deep".into());
                }
                let sub = open_at(dir, name, OFlags::DIRECTORY)
                    .map_err(|_| format!("{path} cannot be read"))?;
                self.data(&sub, &path, depth + 1)?;
                continue;
            }
            let left = self.storage_bytes.saturating_sub(self.data_bytes);
            self.data_bytes += self.file(dir, name, path, left)?;
        }
        Ok(())
    }
}

/// The files of one plugin that a copy takes.
fn files_of(plugins: &OwnedFd, row: &InstalledPlugin) -> Result<BTreeMap<String, Stamp>, String> {
    let folder = open_at(plugins, &row.id, OFlags::DIRECTORY)
        .map_err(|_| "its folder cannot be read".to_string())?;
    let mut walk = Walk {
        files: BTreeMap::new(),
        entries: 0,
        data_bytes: 0,
        storage_bytes: row.storage_bytes,
    };
    walk.file(&folder, MANIFEST, MANIFEST.into(), MAX_MANIFEST_BYTES)?;
    walk.file(&folder, WASM, WASM.into(), MAX_WASM_BYTES)?;
    match open_at(&folder, "data", OFlags::DIRECTORY) {
        Ok(data) => walk.data(&data, "data", 1)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err("data is not a plain folder".into()),
    }
    Ok(walk.files)
}

fn look(dhruva: &Path) -> Result<Look, CopyError> {
    let (sources, bad_rows) = rows(dhruva)?;
    let mut out = Look {
        list: BTreeMap::new(),
        sources: BTreeMap::new(),
        skipped: bad_rows,
    };
    if sources.is_empty() {
        return Ok(out);
    }
    let plugins = open_dir(&dhruva.join("plugins"))?;
    for s in sources {
        let id = s.row.id.clone();
        if !valid_folder_id(&id) {
            out.skipped.push((id, "its id is not valid".into()));
            continue;
        }
        match files_of(&plugins, &s.row) {
            Ok(files) => {
                let row = InstalledPlugin {
                    // Says nothing about what the plugin does.
                    notices_muted: false,
                    ..s.row.clone()
                };
                let row = format!("{row:?} {:?} {:?}", s.ever, s.settings);
                out.list.insert(id.clone(), Listed { row, files });
                out.sources.insert(id, s);
            }
            Err(why) => out.skipped.push((id, why)),
        }
    }
    Ok(out)
}

impl Look {
    /// How long until no file listed counts as just changed; `None` when
    /// none does.
    fn unsettled(&self) -> Option<Duration> {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let now = i128::try_from(since_epoch.as_nanos()).unwrap_or(0);
        let just = i128::try_from(JUST_CHANGED.as_nanos()).unwrap_or(0);
        self.list
            .values()
            .flat_map(|l| l.files.values())
            .map(|s| now - (i128::from(s.2) * 1_000_000_000 + i128::from(s.3)))
            // A time far ahead is a clock that was set back, not a change.
            .filter(|age| age.abs() < just)
            .min()
            .map(|age| Duration::from_nanos(u64::try_from((just - age).min(just)).unwrap_or(0)))
    }
}

/// Bytes a plugin's copied files (and with `cache` its compiled code) take on
/// the disk.
fn held_by(folder: &Path, cache: bool) -> u64 {
    fn under(path: &Path) -> u64 {
        let Ok(m) = fs::symlink_metadata(path) else {
            return 0;
        };
        if !m.is_dir() {
            // A sparse file gives back only what it holds.
            return m.len().min(m.blocks().saturating_mul(512));
        }
        fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| under(&e.path()))
            .sum()
    }
    if cache {
        under(folder)
    } else {
        ["data", MANIFEST, WASM]
            .iter()
            .map(|n| under(&folder.join(n)))
            .sum()
    }
}

/// Bytes of the files of these plugins.
fn bytes_of<'a>(listed: impl Iterator<Item = &'a Listed>) -> u64 {
    listed.flat_map(|l| l.files.values()).map(|s| s.0).sum()
}

/// Remove a plugin's copied files. The compile cache stays for the next one.
fn remove_files(folder: &Path) -> io::Result<()> {
    let gone = |r: io::Result<()>| match r {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    gone(fs::remove_dir_all(folder.join("data")))?;
    gone(fs::remove_file(folder.join(MANIFEST)))?;
    gone(fs::remove_file(folder.join(WASM)))
}

/// The limits of one copy while its files are written.
struct Budget {
    until: Instant,
    /// The stop counter at the start.
    stop: u64,
    /// Bytes still to write.
    left: u64,
}

/// What one copy works on.
struct Target {
    manager: Arc<PluginManager>,
    store: Arc<PluginStore>,
    code: Arc<PackageCode>,
    /// The engine's data folder.
    data: PathBuf,
}

impl Target {
    fn folder(&self, id: &str) -> io::Result<PathBuf> {
        self.code.folder(id)
    }

    fn free(&self) -> Result<u64, CopyError> {
        let hook = lock(&self.manager.shared.free_space).clone();
        match hook {
            Some(f) => Ok(f()),
            None => Ok(crate::import::free_bytes(&self.data)?),
        }
    }

    /// Room for `need` more bytes with `back` given back, and enough left for
    /// the plugins to run.
    fn room(&self, need: u64, back: u64) -> Result<(), CopyError> {
        if self.free()?.saturating_add(back) < need.saturating_add(DISK_RESUME_ABOVE) {
            return Err(CopyError::NoSpace);
        }
        Ok(())
    }

    fn may_go_on(&self, budget: &Budget) -> Result<(), CopyError> {
        if self.manager.shared.copy_stop.load(Ordering::SeqCst) != budget.stop {
            return Err(CopyError::Failed(STOPPED_TEXT.into()));
        }
        if Instant::now() >= budget.until {
            return Err(CopyError::Failed(TOO_SLOW_TEXT.into()));
        }
        self.room(budget.left, 0)
    }

    fn within(&self) -> Duration {
        #[cfg(feature = "test-hooks")]
        if let Some(d) = self.manager.shared.copy_within {
            return d;
        }
        COPY_WITHIN
    }

    /// Master off and both hosts gone.
    fn rest(&self) -> Result<(), CopyError> {
        self.store.set_master_on(false)?;
        let (tx, rx) = channel();
        if !self.manager.shared.inbox.push_ctl(Cmd::Rest(tx))
            || rx.recv_timeout(REST_WITHIN).is_err()
        {
            return Err(CopyError::Failed("The plugins did not stop.".into()));
        }
        Ok(())
    }

    /// Take a plugin out of the copy. `whole`: with its compile cache.
    fn remove(&self, id: &str, whole: bool) -> Result<(), CopyError> {
        self.manager
            .shared
            .inbox
            .push_ctl(Cmd::Remove(id.to_string()));
        self.manager.shared.fields.remove_plugin(id);
        self.store.remove(id)?;
        if valid_folder_id(id) {
            let folder = self.folder(id)?;
            remove_files(&folder)?;
            if whole {
                match fs::remove_dir_all(&folder) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// The plugins that have a folder or a row here.
    fn present(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.store.list().into_iter().map(|r| r.id).collect();
        if let Ok(rd) = fs::read_dir(self.code.root()) {
            for e in rd.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir())
                    && let Ok(name) = e.file_name().into_string()
                {
                    ids.push(name);
                }
            }
        }
        ids.sort();
        ids.dedup();
        ids
    }

    /// No copy at all (the compile caches go too).
    fn drop_all(&self) -> Result<(), CopyError> {
        match fs::remove_file(self.data.join(LIST)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        self.rest()?;
        for id in self.present() {
            self.remove(&id, true)?;
        }
        Ok(())
    }

    /// Copy the files of one plugin. Never a link: plugins write in place.
    fn copy_files(
        &self,
        dhruva: &Path,
        id: &str,
        listed: &Listed,
        budget: &mut Budget,
    ) -> Result<(), CopyError> {
        let source = open_at(&open_dir(&dhruva.join("plugins"))?, id, OFlags::DIRECTORY)?;
        let folder = self.folder(id)?;
        fs::create_dir_all(folder.join("data"))?;
        let mut piece = vec![0; PIECE_BYTES];
        for (name, stamp) in &listed.files {
            self.may_go_on(budget)?;
            let to = folder.join(name);
            if let Some(dir) = to.parent() {
                fs::create_dir_all(dir)?;
            }
            // One byte more than listed shows a file that grew.
            let mut from = open_file(&source, name)?.take(stamp.0.saturating_add(1));
            let mut file = fs::File::create_new(&to)?;
            loop {
                let n = match from.read(&mut piece) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e.into()),
                };
                self.may_go_on(budget)?;
                file.write_all(&piece[..n])?;
                budget.left = budget.left.saturating_sub(n as u64);
            }
            #[cfg(feature = "test-hooks")]
            if let Some(hook) = &self.manager.shared.copy_hook {
                hook(id, name);
            }
        }
        Ok(())
    }

    /// Copy the plugins in `todo`, then look at Dhruva's again: all of it, or
    /// an error. Those whose component is not the installed one go to
    /// `bad`.
    fn copy_all(
        &self,
        dhruva: &Path,
        before: &Look,
        todo: &[String],
        bad: &mut Vec<(String, String)>,
        mut budget: Budget,
    ) -> Result<(), CopyError> {
        for id in todo {
            self.copy_files(dhruva, id, &before.list[id], &mut budget)?;
        }
        let after = look(dhruva)?;
        if after.list != before.list {
            return Err(CopyError::Changed);
        }
        for id in todo {
            let s = &before.sources[id];
            self.may_go_on(&budget)?;
            let (sha, _) = sha256_file(&self.folder(id)?.join(WASM))?;
            if sha != s.row.sha256 {
                bad.push((
                    id.clone(),
                    "its file is not the one that was installed".into(),
                ));
                self.remove(id, true)?;
                continue;
            }
            let mut row = s.row.clone();
            row.granted.retain(|p| {
                matches!(p, Permission::FieldsRead | Permission::ChartQuery)
                    && !s.row.revoked.contains(p)
            });
            row.revoked = Vec::new();
            row.notices_muted = true;
            self.store.upsert(&row)?;
            self.store.set_facts(id, s.ever, s.network)?;
            if let Some(json) = &s.settings {
                self.store.set_settings(id, json)?;
            }
        }
        Ok(())
    }

    /// Plugins of the copy that its own engine turned off.
    fn struck_off(&self, list: &List) -> Vec<(String, String)> {
        let states = lock(&self.manager.shared.states);
        list.keys()
            .filter_map(|id| {
                let why = match states.get(id) {
                    Some(PluginState::TurnedOff { reason }) => reason.clone(),
                    _ if self.store.get(id).is_ok_and(|r| r.is_some_and(|r| !r.on)) => {
                        STRUCK_OFF.to_string()
                    }
                    _ => return None,
                };
                Some((id.clone(), why))
            })
            .collect()
    }

    /// The list kept beside the copy that is there.
    fn kept(&self) -> Option<Kept> {
        fs::read(self.data.join(LIST))
            .ok()
            .and_then(|b| serde_json::from_slice::<Kept>(&b).ok())
    }

    /// Is it in the copy, or known to be no good, and as it was?
    fn same(&self, kept: &Option<Kept>, id: &String, l: &Listed) -> bool {
        kept.as_ref().is_some_and(|k| {
            k.list.get(id) == Some(l)
                && (k.bad.iter().any(|b| &b.0 == id) || matches!(self.store.get(id), Ok(Some(_))))
        })
    }

    fn take(
        &self,
        dhruva: &Path,
        taken: DateTime<Utc>,
        stop: u64,
    ) -> Result<CopyReport, CopyError> {
        let mut before = look(dhruva)?;
        // A file written twice within a tick of the clock has one change
        // time: wait until the newest is old enough, and look again.
        if let Some(wait) = before.unsettled() {
            std::thread::sleep(wait + Duration::from_millis(20));
            before = look(dhruva)?;
            if before.unsettled().is_some() {
                return Err(CopyError::Changed);
            }
        }
        let kept = self.kept();
        let todo: Vec<String> = before
            .list
            .iter()
            .filter(|(id, l)| !self.same(&kept, id, l))
            .map(|(id, _)| id.clone())
            .collect();
        let gone: Vec<String> = self
            .present()
            .into_iter()
            .filter(|id| !before.list.contains_key(id))
            .collect();
        let mut bad: Vec<(String, String)> = kept
            .as_ref()
            .map(|k| k.bad.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|b| before.list.contains_key(&b.0) && !todo.contains(&b.0))
            .collect();
        let as_it_was = todo.is_empty() && gone.is_empty() && bad.len() == kept_bad(&kept);
        if !as_it_was {
            let need = bytes_of(todo.iter().map(|id| &before.list[id]));
            let mut back = 0u64;
            for (ids, cache) in [(&todo, false), (&gone, true)] {
                for id in ids.iter().filter(|id| valid_folder_id(id)) {
                    back = back.saturating_add(held_by(&self.folder(id)?, cache));
                }
            }
            self.room(need, back)?;
            // Without its list a half copy counts for nothing.
            match fs::remove_file(self.data.join(LIST)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
            self.rest()?;
            for id in &gone {
                self.remove(id, true)?;
            }
            for id in &todo {
                self.remove(id, false)?;
            }
            let budget = Budget {
                until: Instant::now() + self.within(),
                stop,
                left: need,
            };
            let done = self
                .copy_all(dhruva, &before, &todo, &mut bad, budget)
                // Everything is on the disk before the list says so.
                .and_then(|()| {
                    let dir = fs::File::open(&self.data)?;
                    Ok(rustix::fs::syncfs(&dir).map_err(io::Error::from)?)
                });
            if let Err(e) = done {
                self.drop_all()?;
                // A file that went or changed its kind is a change too.
                return Err(match look(dhruva) {
                    Ok(now) if now.list == before.list => e,
                    Ok(_) => CopyError::Changed,
                    Err(e) => e,
                });
            }
            let kept = Kept {
                list: before.list.clone(),
                bad: bad.clone(),
            };
            let json = serde_json::to_vec(&kept).map_err(|e| CopyError::Failed(e.to_string()))?;
            write_atomic(&self.data.join(LIST), &json)?;
        }
        let mut off = self.struck_off(&before.list);
        off.retain(|(id, _)| !bad.iter().any(|b| &b.0 == id));
        let in_copy = before.list.len() - bad.len() - off.len();
        let copied = todo
            .iter()
            .filter(|id| !off.iter().any(|o| &&o.0 == id) && !bad.iter().any(|b| &&b.0 == id))
            .count();
        // With nothing to run, no host is started.
        let start = in_copy > 0 && !self.store.master_on();
        if start {
            install::set_master(&self.manager, true);
        }
        let mut skipped = before.skipped;
        skipped.extend(bad);
        skipped.extend(off);
        skipped.sort();
        Ok(CopyReport {
            copied,
            unchanged: in_copy - copied,
            skipped,
            taken,
            restarted: start || !as_it_was,
        })
    }
}

fn kept_bad(kept: &Option<Kept>) -> usize {
    kept.as_ref().map_or(0, |k| k.bad.len())
}

impl Engine {
    fn copy_target(&self) -> Result<Target, CopyError> {
        let manager = self
            .plugin_manager()
            .filter(|m| m.shared.copies)
            .ok_or(CopyError::NotForCopies)?;
        let unavailable = || CopyError::Failed("Plugins are not available.".into());
        let store = manager.store().ok_or_else(unavailable)?.clone();
        let code = manager.shared.files.clone().ok_or_else(unavailable)?;
        let data = code.root().parent().ok_or_else(unavailable)?.to_path_buf();
        Ok(Target {
            manager: manager.clone(),
            store,
            code,
            data,
        })
    }

    /// Bytes a first copy of the plugins of `dhruva_data` takes; 0 when they
    /// cannot be read.
    pub fn plugins_bytes_to_copy(dhruva_data: &Path) -> u64 {
        look(dhruva_data).map_or(0, |l| bytes_of(l.list.values()))
    }

    /// Bytes [`plugins_take_copy`](Self::plugins_take_copy) would write
    /// now: the files of the plugins that are new or changed. 0 when nothing
    /// has changed, or when it cannot be read.
    pub fn plugins_bytes_to_take(&self, dhruva_data: &Path) -> u64 {
        let Ok(target) = self.copy_target() else {
            return 0;
        };
        let _one_at_a_time = lock(&target.manager.shared.install_lock);
        look(dhruva_data).map_or(0, |l| {
            let kept = target.kept();
            let todo = l.list.iter().filter(|(id, l)| !target.same(&kept, id, l));
            bytes_of(todo.map(|(_, l)| l))
        })
    }

    /// Make this engine's plugins a copy of those of `dhruva_data` that are
    /// on there, and run them. Only an engine opened with `plugin_copies`.
    /// With nothing changed, nothing is stopped or copied. After an error no
    /// plugin runs.
    pub fn plugins_take_copy(&self, dhruva_data: &Path) -> Result<CopyReport, CopyError> {
        let target = self.copy_target()?;
        // Read before the wait for the lock: a stop meant for this one.
        let stop = target.manager.shared.copy_stop.load(Ordering::SeqCst);
        let _one_at_a_time = lock(&target.manager.shared.install_lock);
        let taken = target.manager.shared.drafts.now();
        target.take(dhruva_data, taken, stop).inspect_err(|_| {
            // The old copy may be out of date in any way: nothing runs.
            if let Err(e) = target.rest() {
                eprintln!("dhruva: {e:?}");
            }
        })
    }

    /// End the copy that goes now, from another thread: it fails with
    /// [`STOPPED_TEXT`] and leaves no copy. Does nothing on another engine,
    /// or with no copy going.
    pub fn plugins_stop_copy(&self) {
        if let Ok(target) = self.copy_target() {
            target
                .manager
                .shared
                .copy_stop
                .fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Delete the copy and its compiled code, for when no AI app is let in
    /// any more. The next [`plugins_take_copy`](Self::plugins_take_copy)
    /// makes it again.
    pub fn plugins_drop_copy(&self) -> Result<(), CopyError> {
        let target = self.copy_target()?;
        let _one_at_a_time = lock(&target.manager.shared.install_lock);
        target.drop_all()
    }

    /// Stop the copied plugins: master off, the hosts end. The next
    /// [`plugins_take_copy`](Self::plugins_take_copy) starts them again. Does
    /// nothing on another engine.
    pub fn plugins_rest(&self) {
        let Ok(target) = self.copy_target() else {
            return;
        };
        let _one_at_a_time = lock(&target.manager.shared.install_lock);
        if let Err(e) = target.rest() {
            eprintln!("dhruva: {e:?}");
        }
    }
}
