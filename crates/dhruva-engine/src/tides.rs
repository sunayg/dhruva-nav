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
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::Duration;

use dhruva_core::{LatLon, bearing_deg, distance_nm};
use dhruva_tides::{
    Prediction, SourceSpec, StationId, StationInfo, StationState, TideError, TideLibrary,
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
    /// Paths of the user's copies, in priority order.
    user: Vec<PathBuf>,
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
        user: read_list(s, KEY_FILES, "tide files"),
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

fn key_of(p: &Path) -> String {
    p.to_string_lossy().into_owned()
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
        let key = key_of(p);
        out.push(
            old.iter()
                .find(|i| i.key == key)
                .cloned()
                .unwrap_or_else(|| placeholder(key, file_name(p), false, true)),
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
    let tmp = match path.file_name() {
        Some(n) => path.with_file_name(format!("{}.tmp", n.to_string_lossy())),
        None => path.with_extension("tmp"),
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

/// Write the built-in files that are switched on and load every source.
fn load_all(dir: &Path, cfg: &Config) -> (TideLibrary, Vec<TideSourceInfo>) {
    let builtin_dir = dir.join(BUILTIN_DIR);
    let dir_error = if builtin_files()
        .iter()
        .any(|(k, ..)| !cfg.builtin_off.iter().any(|o| o == k))
    {
        fs::create_dir_all(&builtin_dir)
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
            key: key_of(p),
            name: file_name(p),
            path: p.clone(),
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
        e => EngineError::InvalidInput(e.to_string()),
    }
}

fn is_idx(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("idx"))
}

/// The HARMONIC file of an IDX: same path without the extension.
fn companion(idx: &Path) -> Option<PathBuf> {
    is_idx(idx).then(|| idx.with_extension(""))
}

fn same_bytes(path: &Path, bytes: &[u8]) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64)
        && fs::read(path).is_ok_and(|have| have == bytes)
}

impl Tides {
    pub(crate) fn new(data_dir: PathBuf) -> Tides {
        Tides {
            dir: data_dir,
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
            let Some(cfg) = lock(&self.state).latest.take() else {
                let mut st = lock(&self.state);
                st.running = false;
                st.loading = false;
                self.changed.notify_all();
                return;
            };
            let loaded = catch_unwind(AssertUnwindSafe(|| load_all(&self.dir, &cfg)));
            let (lib, infos) = loaded.unwrap_or_else(|_| {
                let mut infos = plan(&cfg, &[]);
                for i in &mut infos {
                    if i.enabled {
                        i.error = Some("tide loading failed".into());
                    }
                }
                (TideLibrary::load(&[]).0, infos)
            });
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
        let away = from_pos.map(|f| {
            let s: &StationInfo = &p.info;
            (distance_nm(f, s.pos), bearing_deg(f, s.pos))
        });
        Ok((p, away))
    }

    pub(crate) fn station_day(&self, id: &str, y: i32, m: u32, d: u32) -> Result<(i64, i64)> {
        self.library()
            .station_day(&StationId(id.to_string()), y, m, d)
            .map_err(tide_err)
    }

    /// Copy the files into `user-tides/` and load them. Files already in the
    /// list (same content) are not added again. The first failure is
    /// returned after the other files were handled.
    pub(crate) fn add_files(
        self: &Arc<Self>,
        paths: &[PathBuf],
        settings: &dyn Settings,
        notify: Notify,
    ) -> Result<()> {
        let _edit = lock(&self.edit);
        let mut cfg = read_config(settings);
        let dir = self.user_dir();
        fs::create_dir_all(&dir).map_err(|e| {
            EngineError::InvalidInput(format!("cannot create {}: {e}", dir.display()))
        })?;
        let mut first_err = None;
        let before = cfg.user.len();
        for p in paths {
            // The HARMONIC file picked with its IDX is copied with it.
            if paths.iter().any(|q| companion(q).as_deref() == Some(p)) {
                continue;
            }
            match copy_in(p, &dir, &cfg.user) {
                Ok(Some(copy)) => cfg.user.push(copy),
                Ok(None) => {}
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        if cfg.user.len() != before {
            save(settings, KEY_FILES, &cfg.user)?;
            self.reload(cfg, notify);
        }
        first_err.map_or(Ok(()), Err)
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
            return Err(EngineError::InvalidInput(
                "built-in tide data cannot be removed".into(),
            ));
        }
        let Some(n) = cfg.user.iter().position(|p| key_of(p) == key) else {
            return Err(EngineError::NotFound);
        };
        let gone = cfg.user.remove(n);
        save(settings, KEY_FILES, &cfg.user)?;
        self.reload(cfg, notify);
        // Only our own copies are deleted.
        let dir = self.user_dir();
        let mut doomed = vec![gone.clone()];
        doomed.extend(companion(&gone));
        let mut err = None;
        for f in doomed {
            if f.parent() == Some(dir.as_path()) {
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
        let Some(n) = cfg.user.iter().position(|p| key_of(p) == key) else {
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
            return Err(EngineError::InvalidInput(format!(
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

/// Copy one picked file (and its HARMONIC file, for an IDX) into `dir`.
/// `None`: a file with the same content is listed already.
fn copy_in(src: &Path, dir: &Path, listed: &[PathBuf]) -> Result<Option<PathBuf>> {
    let read = |p: &Path| {
        fs::read(p)
            .map_err(|e| EngineError::InvalidInput(format!("cannot read {}: {e}", p.display())))
    };
    let bytes = read(src)?;
    if listed.iter().any(|l| same_bytes(l, &bytes)) {
        return Ok(None);
    }
    let harmonic = match companion(src) {
        Some(h) if h.is_file() => Some(read(&h)?),
        _ => None,
    };
    let stem = src
        .file_stem()
        .map_or_else(|| "tides".into(), |s| s.to_string_lossy().into_owned());
    let ext = src
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let taken = |name: &str| dir.join(name).exists() || dir.join(format!("{name}.tmp")).exists();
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
            .map_err(|e| EngineError::InvalidInput(format!("cannot write {}: {e}", p.display())))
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
    Ok(Some(target))
}
