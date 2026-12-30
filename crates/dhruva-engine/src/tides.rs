// SPDX-License-Identifier: GPL-3.0-or-later
//! Tide and current data in the engine: the two built-in files, the user's
//! files, and the library built from them.
//!
//! The library loads on its own thread (at open and after each change of
//! sources) and is swapped in under its own `RwLock`; no other engine lock is
//! held for that. A change that arrives while a load runs is not lost: the
//! running load finishes and the thread loads once more with the latest
//! settings (the latest request wins; the ones in between are skipped).
//! A tide error never reaches the anchor watch or the position code.

use std::fs;
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use dhruva_core::{LatLon, bearing_deg, distance_nm};
use dhruva_tides::{
    Prediction, SourceSpec, StationId, StationInfo, StationState, TideError, TideLibrary, TideNow,
    builtin_files,
};

use crate::error::EngineError;

type Result<T> = std::result::Result<T, EngineError>;

const BUILTIN_DIR: &str = "builtin-tides";
const USER_DIR: &str = "user-tides";
const KEY_FILES: &str = "tide_files";
const KEY_BUILTIN_OFF: &str = "tides_builtin_off";

/// A source of tide data as the app lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct TideSourceInfo {
    /// `builtin:xtide`, `builtin:ticon`, or the path of the user's copy.
    pub key: String,
    pub name: String,
    pub builtin: bool,
    pub enabled: bool,
    /// The library is being (re)loaded.
    pub loading: bool,
    pub stations: usize,
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

/// Where the settings live: the engine's key/value store.
pub(crate) trait Settings {
    fn get(&self, key: &str) -> Result<Option<String>>;
    fn set(&self, key: &str, value: &str) -> Result<()>;
}

/// Called after each load.
pub(crate) type Notify = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Default, PartialEq)]
struct Config {
    /// File names of the user's copies in `user-tides/`, in priority
    /// order. A name, not a path, so the data folder can move.
    user: Vec<String>,
    /// Keys of the built-in sources that are switched off.
    builtin_off: Vec<String>,
}

fn read_list<T: serde::de::DeserializeOwned>(s: &dyn Settings, key: &str, what: &str) -> Vec<T> {
    match s.get(key) {
        Ok(None) => Vec::new(),
        Ok(Some(json)) => serde_json::from_str(&json).unwrap_or_else(|e| {
            eprintln!("dhruva: stored {what} are unreadable ({e}): {json}");
            Vec::new()
        }),
        Err(e) => {
            eprintln!("dhruva: cannot read stored {what}: {e}");
            Vec::new()
        }
    }
}

fn read_config(s: &dyn Settings) -> Config {
    Config {
        user: read_list::<String>(s, KEY_FILES, "tide files")
            .iter()
            .map(|p| file_name(Path::new(p)))
            .collect(),
        builtin_off: read_list(s, KEY_BUILTIN_OFF, "tide switches"),
    }
}

fn save<T: serde::Serialize>(s: &dyn Settings, key: &str, v: &[T]) -> Result<()> {
    let json = serde_json::to_string(v).map_err(|e| EngineError::Store(e.to_string()))?;
    s.set(key, &json)
}

struct State {
    sources: Vec<TideSourceInfo>,
    loading: bool,
    /// A load thread is running.
    running: bool,
    /// The newest settings not yet loaded.
    latest: Option<Config>,
}

pub(crate) struct Tides {
    dir: PathBuf,
    /// The engine is gone: a running load stops writing and swapping.
    closed: AtomicBool,
    /// Test hook: no tide library; `reload` does nothing.
    off: AtomicBool,
    lib: RwLock<Arc<TideLibrary>>,
    state: Mutex<State>,
    changed: Condvar,
    /// Held for a whole change of the source list.
    edit: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into())
}

fn placeholder(key: String, name: String, builtin: bool, enabled: bool) -> TideSourceInfo {
    TideSourceInfo {
        key,
        name,
        builtin,
        enabled,
        loading: false,
        stations: 0,
        error: None,
        warnings: Vec::new(),
    }
}

/// The source list for `cfg`, keeping what is known of sources already
/// loaded. User sources first, then the built-in ones.
fn plan(cfg: &Config, old: &[TideSourceInfo]) -> Vec<TideSourceInfo> {
    let mut out = Vec::new();
    for p in &cfg.user {
        let key = p.clone();
        out.push(
            old.iter()
                .find(|i| i.key == key)
                .cloned()
                .unwrap_or_else(|| placeholder(key, p.clone(), false, true)),
        );
    }
    for (key, name, _, _) in builtin_files() {
        let enabled = !cfg.builtin_off.iter().any(|k| k == key);
        let mut i = old
            .iter()
            .find(|i| i.key == key)
            .cloned()
            .unwrap_or_else(|| placeholder(key.into(), name.into(), true, enabled));
        i.enabled = enabled;
        out.push(i);
    }
    out
}

/// Write `bytes` to `path` unless it holds them already: beside, then
/// rename, so a kill mid-write leaves the old file or none.
fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // A name no other writer uses, so a load that outlives its engine
    // cannot clash with the next one.
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let suffix = format!(".{}-{n}.tmp", std::process::id());
    let tmp = match path.file_name() {
        Some(f) => path.with_file_name(format!("{}{suffix}", f.to_string_lossy())),
        None => path.with_extension(suffix.trim_start_matches('.')),
    };
    let r = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

fn ensure_builtin(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64)
        && fs::read(path).is_ok_and(|have| have == bytes)
    {
        return Ok(());
    }
    write_file(path, bytes)
}

/// Make one folder, never its parents: a data folder that was removed (the
/// engine is gone) is not brought back.
fn make_dir(p: &Path) -> std::io::Result<()> {
    match fs::create_dir(p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && p.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

/// Write the built-in files that are switched on and load every source.
/// Nothing is written once `closed` is set.
fn load_all(dir: &Path, cfg: &Config, closed: &AtomicBool) -> (TideLibrary, Vec<TideSourceInfo>) {
    let builtin_dir = dir.join(BUILTIN_DIR);
    let dir_error = if builtin_files()
        .iter()
        .any(|(k, ..)| !cfg.builtin_off.iter().any(|o| o == k))
    {
        make_dir(&builtin_dir)
            .err()
            .map(|e| format!("cannot write {}: {e}", builtin_dir.display()))
    } else {
        None
    };

    let mut specs: Vec<SourceSpec> = Vec::new();
    // One entry per source, in list order: Some(error) when it never
    // reached the library.
    let mut infos = plan(cfg, &[]);
    let mut skipped: Vec<Option<String>> = Vec::new();
    for p in &cfg.user {
        specs.push(SourceSpec {
            key: p.clone(),
            name: p.clone(),
            path: dir.join(USER_DIR).join(p),
        });
        skipped.push(None);
    }
    for (key, name, file, bytes) in builtin_files() {
        if cfg.builtin_off.iter().any(|k| k == key) {
            skipped.push(Some(String::new()));
            continue;
        }
        let path = builtin_dir.join(file);
        let written = match &dir_error {
            Some(e) => Err(e.clone()),
            None if closed.load(Ordering::Relaxed) => Err("engine closed".into()),
            None => ensure_builtin(&path, bytes)
                .map_err(|e| format!("cannot write {}: {e}", path.display())),
        };
        match written {
            Ok(()) => {
                specs.push(SourceSpec {
                    key: key.into(),
                    name: name.into(),
                    path,
                });
                skipped.push(None);
            }
            Err(e) => skipped.push(Some(e)),
        }
    }

    let (lib, statuses) = TideLibrary::load(&specs);
    let mut statuses = statuses.into_iter();
    for (info, skip) in infos.iter_mut().zip(skipped) {
        match skip {
            Some(e) if e.is_empty() => {} // switched off
            Some(e) => info.error = Some(e),
            None => {
                if let Some(s) = statuses.next() {
                    info.stations = s.stations;
                    info.error = s.error;
                    info.warnings = s.warnings;
                }
            }
        }
    }
    (lib, infos)
}

fn tide_err(e: TideError) -> EngineError {
    match e {
        TideError::NotFound(_) => EngineError::NotFound,
        e => EngineError::Tide(e.to_string()),
    }
}

/// Distance (nm) and bearing (deg true) from `from` to the station.
fn away(from: Option<LatLon>, s: &StationInfo) -> Option<(f64, f64)> {
    from.map(|f| (distance_nm(f, s.pos), bearing_deg(f, s.pos)))
}

fn is_idx(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("idx"))
}

/// The HARMONIC file of an IDX: same path without the extension.
fn companion(idx: &Path) -> Option<PathBuf> {
    is_idx(idx).then(|| idx.with_extension(""))
}

/// Read a picked file whole, after the size check (a huge file is refused
/// by name, nothing is read).
fn read_picked(p: &Path) -> Result<Vec<u8>> {
    dhruva_tides::check_file_size(p).map_err(|e| EngineError::Tide(e.to_string()))?;
    fs::read(p).map_err(|e| EngineError::Tide(format!("cannot read {}: {e}", p.display())))
}

/// True when `path` holds `bytes`. Only a file of the same length is read,
/// and `bytes` is capped already, so this reads at most the cap.
fn same_bytes(path: &Path, bytes: &[u8]) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64)
        && fs::read(path).is_ok_and(|have| have == bytes)
}

impl Tides {
    pub(crate) fn new(data_dir: PathBuf) -> Tides {
        Tides {
            dir: data_dir,
            closed: AtomicBool::new(false),
            off: AtomicBool::new(false),
            lib: RwLock::new(Arc::new(TideLibrary::load(&[]).0)),
            state: Mutex::new(State {
                sources: Vec::new(),
                loading: false,
                running: false,
                latest: None,
            }),
            changed: Condvar::new(),
            edit: Mutex::new(()),
        }
    }

    /// Called when the engine is dropped. The load thread is not joined
    /// (a drop must stay quick); it stops at its next step.
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }

    /// Switch the tide library off for good: no load ever starts.
    pub(crate) fn disable(&self) {
        self.off.store(true, Ordering::Relaxed);
    }

    fn user_dir(&self) -> PathBuf {
        self.dir.join(USER_DIR)
    }

    /// The first load, with the stored settings.
    pub(crate) fn start(self: &Arc<Self>, settings: &dyn Settings, notify: Notify) {
        let cfg = read_config(settings);
        self.reload(cfg, notify);
    }

    /// Ask for a load of `cfg`. Returns at once; `loading` is set before
    /// this returns.
    fn reload(self: &Arc<Self>, cfg: Config, notify: Notify) {
        if self.off.load(Ordering::Relaxed) {
            return;
        }
        let mut st = lock(&self.state);
        st.sources = plan(&cfg, &st.sources);
        st.latest = Some(cfg);
        st.loading = true;
        if st.running {
            return;
        }
        st.running = true;
        let me = self.clone();
        let spawned = std::thread::Builder::new()
            .name("dhruva-tides".into())
            .spawn(move || me.load_loop(notify));
        if let Err(e) = spawned {
            let msg = format!("cannot start tide loading: {e}");
            eprintln!("dhruva: {msg}");
            st.running = false;
            st.loading = false;
            st.latest = None;
            for i in &mut st.sources {
                i.error = Some(msg.clone());
            }
            self.changed.notify_all();
        }
    }

    fn load_loop(&self, notify: Notify) {
        loop {
            if self.closed.load(Ordering::Relaxed) {
                return;
            }
            let Some(cfg) = lock(&self.state).latest.take() else {
                let mut st = lock(&self.state);
                st.running = false;
                st.loading = false;
                self.changed.notify_all();
                return;
            };
            let loaded = catch_unwind(AssertUnwindSafe(|| load_all(&self.dir, &cfg, &self.closed)));
            let (lib, infos) = loaded.unwrap_or_else(|_| {
                let mut infos = plan(&cfg, &[]);
                for i in &mut infos {
                    if i.enabled {
                        i.error = Some("tide loading failed".into());
                    }
                }
                (TideLibrary::load(&[]).0, infos)
            });
            if self.closed.load(Ordering::Relaxed) {
                return;
            }
            let more = {
                let mut st = lock(&self.state);
                *self.lib.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(lib);
                st.sources = infos;
                let more = st.latest.is_some();
                if !more {
                    st.running = false;
                    st.loading = false;
                }
                self.changed.notify_all();
                more
            };
            notify();
            if !more {
                return;
            }
        }
    }

    /// Wait until no load is running or waiting. False on timeout.
    pub(crate) fn wait(&self, timeout: Duration) -> bool {
        let st = lock(&self.state);
        let (st, _) = self
            .changed
            .wait_timeout_while(st, timeout, |s| s.loading)
            .unwrap_or_else(|e| e.into_inner());
        !st.loading
    }

    pub(crate) fn sources(&self) -> Vec<TideSourceInfo> {
        let st = lock(&self.state);
        st.sources
            .iter()
            .cloned()
            .map(|mut i| {
                i.loading = st.loading && i.enabled;
                i
            })
            .collect()
    }

    fn library(&self) -> Arc<TideLibrary> {
        self.lib.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub(crate) fn stations_in(
        &self,
        bounds: dhruva_core::Bounds,
        at_s: i64,
        max: usize,
    ) -> Vec<StationState> {
        // The read lock is released before the (slow) prediction.
        let lib = self.library();
        lib.stations_in(bounds, at_s, max)
    }

    pub(crate) fn prediction(
        &self,
        id: &str,
        from_s: i64,
        to_s: i64,
        from_pos: Option<LatLon>,
    ) -> Result<(Prediction, Option<(f64, f64)>)> {
        let lib = self.library();
        let p = lib
            .predict(&StationId(id.to_string()), from_s, to_s)
            .map_err(tide_err)?;
        let away = away(from_pos, &p.info);
        Ok((p, away))
    }

    pub(crate) fn now(
        &self,
        id: &str,
        at_s: i64,
        from_pos: Option<LatLon>,
    ) -> Result<(TideNow, Option<(f64, f64)>)> {
        let now = self
            .library()
            .now(&StationId(id.to_string()), at_s)
            .map_err(tide_err)?;
        let away = away(from_pos, &now.info);
        Ok((now, away))
    }

    pub(crate) fn station_day(&self, id: &str, y: i32, m: u32, d: u32) -> Result<(i64, i64)> {
        self.library()
            .station_day(&StationId(id.to_string()), y, m, d)
            .map_err(tide_err)
    }

    /// Copy the files into `user-tides/` and load them. Files already in the
    /// list (same content) are not added again. An IDX takes the HARMONIC
    /// file picked with it (found by name, in any folder) or the one beside
    /// it; a HARMONIC file picked later completes a listed IDX. The first
    /// failure is returned after the other files were handled.
    pub(crate) fn add_files(
        self: &Arc<Self>,
        paths: &[PathBuf],
        settings: &dyn Settings,
        notify: Notify,
    ) -> Result<()> {
        let _edit = lock(&self.edit);
        let mut cfg = read_config(settings);
        let dir = self.user_dir();
        fs::create_dir_all(&dir)
            .map_err(|e| EngineError::Tide(format!("cannot create {}: {e}", dir.display())))?;
        // The HARMONIC file of each picked IDX, from the same pick.
        let mut harmonic_of: Vec<Option<&Path>> = vec![None; paths.len()];
        let mut is_companion = vec![false; paths.len()];
        for (i, p) in paths.iter().enumerate().filter(|(_, p)| is_idx(p)) {
            let want = p.file_stem();
            // The pick in the IDX's own folder first, then any other.
            let fits = |(j, q): &(usize, &PathBuf)| {
                *j != i && !is_idx(q) && !is_companion[*j] && q.file_name() == want
            };
            let found = paths
                .iter()
                .enumerate()
                .find(|c| fits(c) && c.1.parent() == p.parent())
                .or_else(|| paths.iter().enumerate().find(|c| fits(c)));
            if let Some((j, q)) = found {
                harmonic_of[i] = Some(q);
                is_companion[j] = true;
            }
        }
        let mut first_err = None;
        let before = cfg.user.len();
        let mut completed = false;
        for (i, p) in paths.iter().enumerate() {
            if is_companion[i] {
                continue;
            }
            let r = if is_idx(p) {
                // An IDX that is listed already: its picked HARMONIC file
                // completes it.
                if let Some(wrote) = self.refill_listed(p, harmonic_of[i], &cfg, &dir)? {
                    completed |= wrote;
                    continue;
                }
                let listed: Vec<PathBuf> = cfg.user.iter().map(|n| dir.join(n)).collect();
                copy_in(p, harmonic_of[i], &dir, &listed)
            } else {
                match self.complete_listed(p, &cfg, &dir) {
                    Ok(Some(wrote)) => {
                        completed |= wrote;
                        continue;
                    }
                    Ok(None) => {
                        let listed: Vec<PathBuf> = cfg.user.iter().map(|n| dir.join(n)).collect();
                        copy_in(p, None, &dir, &listed)
                    }
                    Err(e) => Err(e),
                }
            };
            match r {
                Ok(Some(copy)) => cfg.user.push(copy),
                Ok(None) => {}
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        if cfg.user.len() != before {
            save(settings, KEY_FILES, &cfg.user)?;
        }
        if cfg.user.len() != before || completed {
            self.reload(cfg, notify);
        }
        first_err.map_or(Ok(()), Err)
    }

    /// A picked non-IDX file that is the HARMONIC file of a listed IDX
    /// becomes that file (replacing a copy with other content). `Some(true)`:
    /// written; `Some(false)`: the same file is there; `None`: not a
    /// companion of any listed IDX.
    fn complete_listed(&self, p: &Path, cfg: &Config, dir: &Path) -> Result<Option<bool>> {
        for name in cfg.user.iter().filter(|n| is_idx(Path::new(n))) {
            let comp = dir.join(name).with_extension("");
            if comp.file_name() == p.file_name() {
                return fill(&comp, p).map(Some);
            }
        }
        Ok(None)
    }

    /// A picked IDX with the content of a listed one: its picked (or
    /// neighbouring) HARMONIC file goes to that source. `None`: the IDX is
    /// not listed, or there is no HARMONIC file to use.
    fn refill_listed(
        &self,
        idx: &Path,
        picked: Option<&Path>,
        cfg: &Config,
        dir: &Path,
    ) -> Result<Option<bool>> {
        let Ok(bytes) = read_picked(idx) else {
            return Ok(None); // copy_in reports the error
        };
        let Some(name) = cfg
            .user
            .iter()
            .find(|n| is_idx(Path::new(n)) && same_bytes(&dir.join(n), &bytes))
        else {
            return Ok(None);
        };
        let beside = companion(idx).filter(|h| h.is_file());
        let Some(h) = picked.map(Path::to_path_buf).or(beside) else {
            return Ok(None);
        };
        fill(&dir.join(name).with_extension(""), &h).map(Some)
    }

    pub(crate) fn remove(
        self: &Arc<Self>,
        key: &str,
        settings: &dyn Settings,
        notify: Notify,
    ) -> Result<()> {
        let _edit = lock(&self.edit);
        let mut cfg = read_config(settings);
        if builtin_files().iter().any(|(k, ..)| *k == key) {
            return Err(EngineError::Tide(
                "built-in tide data cannot be removed".into(),
            ));
        }
        let Some(n) = cfg.user.iter().position(|p| p == key) else {
            return Err(EngineError::NotFound);
        };
        let gone = cfg.user.remove(n);
        save(settings, KEY_FILES, &cfg.user)?;
        // Only our own copies are deleted, and not one that another listed
        // source uses (as its file or as its HARMONIC file).
        let dir = self.user_dir();
        let mut keep: Vec<PathBuf> = Vec::new();
        for o in &cfg.user {
            let o = dir.join(o);
            keep.extend(companion(&o));
            keep.push(o);
        }
        self.reload(cfg, notify);
        let own = dir.join(&gone);
        let mut doomed = vec![own.clone()];
        doomed.extend(companion(&own));
        let mut err = None;
        for f in doomed {
            if f.parent() != Some(dir.as_path()) || keep.contains(&f) {
                continue;
            }
            match fs::remove_file(&f) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    err.get_or_insert(EngineError::Store(format!(
                        "cannot delete {}: {e}",
                        f.display()
                    )));
                }
            }
        }
        err.map_or(Ok(()), Err)
    }

    pub(crate) fn move_source(
        self: &Arc<Self>,
        key: &str,
        up: bool,
        settings: &dyn Settings,
        notify: Notify,
    ) -> Result<()> {
        let _edit = lock(&self.edit);
        let mut cfg = read_config(settings);
        let Some(n) = cfg.user.iter().position(|p| p == key) else {
            return Err(EngineError::NotFound);
        };
        let m = if up { n.checked_sub(1) } else { Some(n + 1) };
        let Some(m) = m.filter(|m| *m < cfg.user.len()) else {
            return Ok(());
        };
        cfg.user.swap(n, m);
        save(settings, KEY_FILES, &cfg.user)?;
        self.reload(cfg, notify);
        Ok(())
    }

    pub(crate) fn set_builtin_enabled(
        self: &Arc<Self>,
        key: &str,
        on: bool,
        settings: &dyn Settings,
        notify: Notify,
    ) -> Result<()> {
        let _edit = lock(&self.edit);
        if !builtin_files().iter().any(|(k, ..)| *k == key) {
            return Err(EngineError::Tide(format!(
                "{key} is not a built-in tide source"
            )));
        }
        let mut cfg = read_config(settings);
        let is_off = cfg.builtin_off.iter().any(|k| k == key);
        if is_off == !on {
            return Ok(());
        }
        if on {
            cfg.builtin_off.retain(|k| k != key);
        } else {
            cfg.builtin_off.push(key.into());
        }
        save(settings, KEY_BUILTIN_OFF, &cfg.builtin_off)?;
        self.reload(cfg, notify);
        Ok(())
    }
}

/// Make `comp` hold the content of `picked`: written beside, then renamed.
/// True when it was written, false when it held that content already.
fn fill(comp: &Path, picked: &Path) -> Result<bool> {
    let bytes = read_picked(picked)?;
    if same_bytes(comp, &bytes) {
        return Ok(false);
    }
    write_file(comp, &bytes)
        .map_err(|e| EngineError::Tide(format!("cannot write {}: {e}", comp.display())))?;
    Ok(true)
}

/// Copy one picked file (and its HARMONIC file, for an IDX) into `dir`;
/// returns the name of the copy. `None`: a file with the same content is
/// listed already. `harmonic`: the HARMONIC file picked with it, if any
/// (else the one beside it is used).
fn copy_in(
    src: &Path,
    harmonic: Option<&Path>,
    dir: &Path,
    listed: &[PathBuf],
) -> Result<Option<String>> {
    let read = read_picked;
    let bytes = read(src)?;
    if listed.iter().any(|l| same_bytes(l, &bytes)) {
        return Ok(None);
    }
    let beside = companion(src).filter(|h| h.is_file());
    let harmonic = match harmonic.map(Path::to_path_buf).or(beside) {
        Some(h) => Some(read(&h)?),
        None => None,
    };
    let stem = src
        .file_stem()
        .map_or_else(|| "tides".into(), |s| s.to_string_lossy().into_owned());
    let ext = src
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let taken = |name: &str| dir.join(name).exists();
    let is_idx_src = is_idx(src);
    // A name not used yet; an IDX and its HARMONIC file share the stem.
    let mut n = 0;
    let (idx_name, harmonic_name) = loop {
        let s = if n == 0 {
            stem.clone()
        } else {
            format!("{stem}-{n}")
        };
        let main = format!("{s}{ext}");
        if !taken(&main) && !(is_idx_src && taken(&s)) {
            break (main, s);
        }
        n += 1;
    };
    let target = dir.join(&idx_name);
    let write = |p: &Path, b: &[u8]| {
        write_file(p, b)
            .map_err(|e| EngineError::Tide(format!("cannot write {}: {e}", p.display())))
    };
    let mut harmonic_copy = None;
    if let Some(h) = &harmonic {
        let hp = dir.join(&harmonic_name);
        write(&hp, h)?;
        harmonic_copy = Some(hp);
    }
    if let Err(e) = write(&target, &bytes) {
        if let Some(hp) = harmonic_copy {
            let _ = fs::remove_file(hp);
        }
        return Err(e);
    }
    Ok(Some(idx_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn make_dir_does_not_recreate_parents() {
        let t = tempfile::tempdir().unwrap();
        let gone = t.path().join("data").join("builtin-tides");
        assert!(make_dir(&gone).is_err());
        assert!(!t.path().join("data").exists());
        let ok = t.path().join("one");
        make_dir(&ok).unwrap();
        make_dir(&ok).unwrap();
        // A file in the way is an error.
        let f = t.path().join("file");
        fs::write(&f, b"x").unwrap();
        assert!(make_dir(&f).is_err());
    }

    #[test]
    fn closed_load_writes_nothing() {
        let t = tempfile::tempdir().unwrap();
        let closed = AtomicBool::new(true);
        let (_, infos) = load_all(t.path(), &Config::default(), &closed);
        assert_eq!(infos.len(), 2);
        assert!(infos.iter().all(|i| i.error.is_some()));
        let files = fs::read_dir(t.path().join(BUILTIN_DIR)).map_or(0, |d| d.count());
        assert_eq!(files, 0);
    }

    #[test]
    fn temp_names_are_unique() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("a");
        write_file(&p, b"1").unwrap();
        write_file(&p, b"2").unwrap();
        assert_eq!(fs::read_dir(t.path()).unwrap().count(), 1);
    }
}
