// SPDX-License-Identifier: GPL-3.0-or-later
//! A second engine runs a copy of Dhruva's installed plugins (AI part 4):
//! the real `assist-probe` in the in-process host, from real files. Needs
//! `scripts/build-plugins.sh`.

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::assist::{AssistRefused, AssistState};
use dhruva_engine::plugins::copy::{
    CopyError, CopyReport, NEWER_TEXT, STOPPED_TEXT, TOO_SLOW_TEXT,
};
use dhruva_engine::plugins::{InProcessLauncher, PluginHooks, PluginState};
use dhruva_engine::{Engine, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::{Permission, UiAction};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use uuid::Uuid;

/// Long, for the first compile of the component in a debug build.
const WAIT: Duration = Duration::from_secs(180);
const ID: &str = "org.example.probe";
const SECOND: &str = "org.example.second";
const APP: Uuid = Uuid::from_u128(1);
const STORAGE: u64 = 1 << 20;

const PERMS: [Permission; 8] = [
    Permission::Position,
    Permission::RoutesRead,
    Permission::Notices,
    Permission::Propose,
    Permission::Files,
    Permission::Network,
    Permission::FieldsRead,
    Permission::ChartQuery,
];

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wasm() -> Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/plugins/assist-probe.wasm"
    );
    std::fs::read(path)
        .unwrap_or_else(|e| panic!("{path}: {e}. Run scripts/build-plugins.sh first."))
}

fn row(id: &str) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: "1.0.0".into(),
        sha256: Sha256::digest(wasm()).into(),
        key: Some([7; 32]),
        source: InstallSource::File,
        on: true,
        granted: PERMS.to_vec(),
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: STORAGE,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

/// Dhruva's data folder, as an install leaves it, and a folder for the copy.
struct Rig {
    dir: TempDir,
    /// Called after each file copied, with the plugin's id and the name.
    hook: Arc<Mutex<Option<Hook>>>,
    /// How long a copy may take; none: as shipped.
    within: Option<Duration>,
}

type Hook = Box<dyn FnMut(&str, &str) + Send>;

impl Rig {
    fn new(ids: &[&str]) -> Rig {
        let rig = Rig {
            dir: TempDir::new().unwrap(),
            hook: Arc::default(),
            within: None,
        };
        std::fs::create_dir_all(rig.dhruva()).unwrap();
        for id in ids {
            rig.install(id);
        }
        rig
    }

    fn dhruva(&self) -> PathBuf {
        self.dir.path().join("dhruva")
    }

    fn folder(&self, id: &str) -> PathBuf {
        self.dhruva().join("plugins").join(id)
    }

    fn copy(&self) -> PathBuf {
        self.dir.path().join("server/data")
    }

    fn copied(&self, id: &str) -> PathBuf {
        self.copy().join("plugins").join(id)
    }

    fn store(&self) -> PluginStore {
        PluginStore::open(&self.dhruva()).unwrap()
    }

    fn install(&self, id: &str) {
        let folder = self.folder(id);
        std::fs::create_dir_all(folder.join("data")).unwrap();
        // A probe can't publish a dataset another one has.
        let forecast = if id == SECOND { "b" } else { "a" };
        std::fs::write(folder.join(format!("data/forecast-{forecast}")), "100000").unwrap();
        std::fs::write(folder.join("plugin.wasm"), wasm()).unwrap();
        std::fs::write(folder.join("package.dhruvaplugin"), "the package").unwrap();
        std::fs::write(folder.join("compiled.bin"), "Dhruva's cache").unwrap();
        std::fs::write(self.dhruva().join("plugins/cache.key"), [1; 32]).unwrap();
        std::fs::write(
            folder.join("plugin.toml"),
            format!(
                "id = \"{id}\"\nname = \"Probe {id}\"\nversion = \"1.0.0\"\napi = \"0.1.0\"\n\
                 author = \"A\"\nlicence = \"MIT\"\nsource = \"https://example.org/p\"\n\
                 description = \"A test.\"\n[files]\n\"plugin.wasm\" = \"{}\"\n",
                "00".repeat(32)
            ),
        )
        .unwrap();
        let store = self.store();
        store.upsert(&row(id)).unwrap();
        store.set_settings(id, r#"{"rings":3}"#).unwrap();
    }

    /// A second engine on the copy's folder.
    fn engine(&self, copies: bool) -> Engine {
        let mut cfg = common::config(&self.dir.path().join("server"), &FakeClock::new());
        if !copies {
            cfg.data_dir = self.dhruva();
        }
        cfg.plugin_copies = copies;
        cfg.plugin_launcher = Some(Arc::new(InProcessLauncher::new()));
        let hook = self.hook.clone();
        cfg.plugin_hooks = PluginHooks {
            copy_hook: Some(Arc::new(move |id: &str, name: &str| {
                if let Some(h) = hook.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    h(id, name);
                }
            })),
            copy_within: self.within,
            ..Default::default()
        };
        common::open(cfg)
    }

    fn take(&self, e: &Engine) -> Result<CopyReport, CopyError> {
        e.plugins_take_copy(&self.dhruva())
    }
}

fn ids(e: &Engine) -> Vec<String> {
    e.assist_plugins().into_iter().map(|p| p.id).collect()
}

/// Who published the forecasts.
fn publishers(e: &Engine) -> Vec<String> {
    e.plugin_fields()
        .unwrap()
        .list_with_generation()
        .into_iter()
        .map(|(f, _)| f.publisher)
        .collect()
}

/// Running, with their tools known and forecasts out: exactly these.
fn wait_up(e: &Engine, want: &[&str]) {
    wait_until("the plugins run", || {
        ids(e) == want && want.iter().all(|w| publishers(e).iter().any(|p| p == w))
    });
    e.plugins_barrier();
}

fn done(e: &Engine, id: &str, tool: &str) -> serde_json::Value {
    let run = e
        .assist_start(APP, id, tool, "{}")
        .unwrap_or_else(|e| panic!("{tool}: {e:?}"));
    wait_until("the run ends", || {
        !matches!(e.assist_state(APP, run), AssistState::Running { .. })
    });
    match e.assist_state(APP, run) {
        AssistState::Done(v) => v,
        other => panic!("{tool}: {other:?}"),
    }
}

/// Every file under `dir` with its bytes and times; SQLite's helpers aside.
fn all_files(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, i64, i64, u64)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let path = e.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with("-wal") || name.ends_with("-shm") {
                continue;
            }
            let m = std::fs::symlink_metadata(&path).unwrap();
            if m.is_dir() {
                todo.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.insert(path, (bytes, m.mtime(), m.mtime_nsec(), m.ino()));
            }
        }
    }
    out
}

#[test]
fn plugins_run_from_the_copy_with_their_settings_and_files() {
    let r = Rig::new(&[ID]);
    let e = r.engine(true);
    assert!(ids(&e).is_empty());
    assert_eq!(Engine::plugins_bytes_to_copy(&r.dhruva()), {
        let f = r.folder(ID);
        ["plugin.toml", "plugin.wasm", "data/forecast-a"]
            .iter()
            .map(|n| std::fs::metadata(f.join(n)).unwrap().len())
            .sum::<u64>()
    });
    let got = r.take(&e).unwrap();
    assert_eq!((got.copied, got.unchanged), (1, 0));
    assert!(got.skipped.is_empty(), "{:?}", got.skipped);
    wait_up(&e, &[ID]);
    let p = &e.assist_plugins()[0];
    assert_eq!(p.name, format!("Probe {ID}"));
    assert!(p.needs_position && p.needs_routes && p.network);
    assert_eq!(p.key.as_ref().map(String::len), Some(64));
    assert_eq!(done(&e, ID, "field")["value"], 100000.0);
    assert_eq!(e.plugin_settings(ID).unwrap(), r#"{"rings":3}"#);
    // A copy, not a link, and not Dhruva's cache.
    let copy = r.copied(ID);
    let ino = |p: PathBuf| std::fs::metadata(p).unwrap().ino();
    for name in ["plugin.wasm", "data/forecast-a"] {
        assert_ne!(ino(copy.join(name)), ino(r.folder(ID).join(name)), "{name}");
    }
    assert!(!copy.join("package.dhruvaplugin").exists());
    assert_ne!(
        std::fs::read(copy.join("compiled.bin")).unwrap_or_default(),
        b"Dhruva's cache"
    );
    assert_ne!(
        std::fs::read(r.copy().join("plugins/cache.key")).unwrap_or_default(),
        [1; 32]
    );
}

#[test]
fn nothing_in_dhruvas_folder_changes() {
    let r = Rig::new(&[ID]);
    std::fs::write(r.folder(ID).join("data/big.part"), "half a download").unwrap();
    let before = all_files(&r.dhruva());
    let e = r.engine(true);
    r.take(&e).unwrap();
    wait_up(&e, &[ID]);
    done(&e, ID, "field");
    assert_eq!(all_files(&r.dhruva()), before);
    assert!(!r.copied(ID).join("data/big.part").exists());

    // The same from a folder that may not be written.
    let dirs = [
        r.dhruva(),
        r.dhruva().join("plugins"),
        r.folder(ID),
        r.folder(ID).join("data"),
    ];
    for name in ["plugins.sqlite-wal", "plugins.sqlite-shm"] {
        let _ = std::fs::remove_file(r.dhruva().join(name));
    }
    let mode = |m| {
        for d in &dirs {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(m)).unwrap();
        }
    };
    mode(0o500);
    std::fs::remove_file(r.copy().join("plugin-copy.json")).unwrap();
    let got = r.take(&e);
    mode(0o700);
    assert_eq!(got.unwrap().copied, 1);
    assert_eq!(all_files(&r.dhruva()), before);
}

#[test]
fn a_change_during_the_copy_is_noticed_and_leaves_no_copy() {
    let r = Rig::new(&[ID]);
    let e = r.engine(true);
    let file = r.folder(ID).join("data/forecast-a");
    let once = AtomicBool::new(true);
    *r.hook.lock().unwrap() = Some(Box::new(move |_, _| {
        if once.swap(false, Ordering::SeqCst) {
            std::fs::write(&file, "100001").unwrap();
        }
    }));
    assert_eq!(r.take(&e).unwrap_err(), CopyError::Changed);
    assert!(!r.copied(ID).exists());
    e.plugins_barrier();
    assert!(ids(&e).is_empty());
    // A change of the rows counts too.
    let store = r.store();
    let once = AtomicBool::new(true);
    *r.hook.lock().unwrap() = Some(Box::new(move |_, _| {
        if once.swap(false, Ordering::SeqCst) {
            store.set_settings(ID, r#"{"rings":4}"#).unwrap();
        }
    }));
    assert_eq!(r.take(&e).unwrap_err(), CopyError::Changed);
    assert!(!r.copied(ID).exists());
    *r.hook.lock().unwrap() = None;
    assert_eq!(r.take(&e).unwrap().copied, 1);
    wait_up(&e, &[ID]);
    assert_eq!(done(&e, ID, "field")["value"], 100001.0);
}

#[test]
fn a_second_copy_copies_only_what_changed() {
    let r = Rig::new(&[ID, SECOND]);
    let e = r.engine(true);
    let counts = || {
        let got = r.take(&e).unwrap();
        (got.copied, got.unchanged)
    };
    assert_eq!(counts(), (2, 0));
    wait_up(&e, &[ID, SECOND]);
    let files = AtomicUsize::new(0);
    let files = Arc::new(files);
    let seen = files.clone();
    *r.hook.lock().unwrap() = Some(Box::new(move |_, _| {
        seen.fetch_add(1, Ordering::SeqCst);
    }));
    assert_eq!(counts(), (0, 2));
    assert_eq!(files.load(Ordering::SeqCst), 0);
    wait_up(&e, &[ID, SECOND]);
    // Resting stops them; the next question wakes them, with nothing copied.
    e.plugins_rest();
    assert!(ids(&e).is_empty());
    assert_eq!(counts(), (0, 2));
    wait_up(&e, &[ID, SECOND]);
    assert_eq!(files.load(Ordering::SeqCst), 0);

    std::fs::write(r.folder(SECOND).join("data/forecast-b"), "99000").unwrap();
    assert_eq!(counts(), (1, 1));
    wait_up(&e, &[ID, SECOND]);
    // Each row fact counts as a change.
    r.store().set_settings(ID, r#"{"rings":5}"#).unwrap();
    assert_eq!(counts(), (1, 1));
    let mut changed = row(ID);
    changed.revoked = vec![Permission::Network];
    r.store().upsert(&changed).unwrap();
    assert_eq!(counts(), (1, 1));
    wait_up(&e, &[ID, SECOND]);
    assert!(!e.assist_plugins()[0].network);
    changed.version = "1.0.1".into();
    r.store().upsert(&changed).unwrap();
    assert_eq!(counts(), (1, 1));
    changed.key = Some([8; 32]);
    r.store().upsert(&changed).unwrap();
    assert_eq!(counts(), (1, 1));
    // The master switch: nothing answers from the copy.
    r.store().set_master_on(false).unwrap();
    assert_eq!(counts(), (0, 0));
    e.plugins_barrier();
    assert!(ids(&e).is_empty());
    assert!(!r.copied(ID).exists() && !r.copied(SECOND).exists());
}

#[test]
fn off_removed_and_half_installed_plugins_are_not_run() {
    let r = Rig::new(&[ID, SECOND, "org.example.off", "org.example.cut"]);
    let mut off = row("org.example.off");
    off.on = false;
    r.store().upsert(&off).unwrap();
    std::fs::write(r.folder("org.example.cut").join("plugin.wasm"), "cut short").unwrap();
    let e = r.engine(true);
    let got = r.take(&e).unwrap();
    assert_eq!(got.copied, 2);
    assert_eq!(got.skipped.len(), 1);
    assert_eq!(got.skipped[0].0, "org.example.cut");
    wait_up(&e, &[ID, SECOND]);
    assert!(!r.copied("org.example.off").exists());
    assert!(!r.copied("org.example.cut").exists());
    // The next question still says so, and copies nothing.
    let again = r.take(&e).unwrap();
    assert_eq!((again.copied, again.unchanged), (0, 2));
    assert_eq!(again.skipped, got.skipped);

    r.store().remove(SECOND).unwrap();
    std::fs::remove_dir_all(r.folder(SECOND)).unwrap();
    r.take(&e).unwrap();
    wait_up(&e, &[ID]);
    assert!(!r.copied(SECOND).exists());
    assert!(!publishers(&e).contains(&SECOND.to_string()));
}

#[test]
fn the_copy_has_no_position_routes_network_or_files_permission() {
    let r = Rig::new(&[ID]);
    let e = r.engine(true);
    r.take(&e).unwrap();
    wait_up(&e, &[ID]);
    let copy = PluginStore::open(&r.copy()).unwrap();
    let got = copy.get(ID).unwrap().unwrap();
    assert_eq!(
        got.granted,
        [Permission::FieldsRead, Permission::ChartQuery]
    );
    assert!(!copy.internet_on());
    // Whatever the store says: no install, no fetch, no proposal, no picker.
    copy.set_internet_on(true).unwrap();
    assert_eq!(
        e.assist_approved(ID, "get", r#"{"try":true}"#),
        Err(AssistRefused::InternetOff)
    );
    assert!(
        e.plugin_inspect(&r.folder(ID).join("package.dhruvaplugin"))
            .is_err()
    );
    assert!(e.drafts().is_empty());
}

#[test]
fn links_pipes_and_huge_folders_are_skipped_by_name() {
    let all = [
        ID,
        "org.example.link",
        "org.example.pipe",
        "org.example.huge",
        "org.example.wasmlink",
    ];
    let r = Rig::new(&all);
    let secret = r.dir.path().join("secret");
    std::fs::write(&secret, "not the plugin's").unwrap();
    symlink(&secret, r.folder("org.example.link").join("data/out")).unwrap();
    let fifo = r.folder("org.example.pipe").join("data/fifo");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    std::fs::File::create(r.folder("org.example.huge").join("data/sparse"))
        .unwrap()
        .set_len(STORAGE + 1)
        .unwrap();
    let wasm_path = r.folder("org.example.wasmlink").join("plugin.wasm");
    let elsewhere = r.dir.path().join("elsewhere.wasm");
    std::fs::rename(&wasm_path, &elsewhere).unwrap();
    symlink(&elsewhere, &wasm_path).unwrap();
    let e = r.engine(true);
    let got = r.take(&e).unwrap();
    assert_eq!(got.copied, 1);
    let mut names: Vec<_> = got.skipped.iter().map(|s| s.0.as_str()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "org.example.huge",
            "org.example.link",
            "org.example.pipe",
            "org.example.wasmlink"
        ]
    );
    wait_up(&e, &[ID]);
    for id in &all[1..] {
        assert!(!r.copied(id).exists(), "{id}");
    }
}

#[test]
fn a_normal_engine_refuses_to_take_a_copy() {
    let r = Rig::new(&[ID]);
    let other = Rig::new(&[SECOND]);
    let e = r.engine(false);
    wait_up(&e, &[ID]);
    assert_eq!(
        e.plugins_take_copy(&other.dhruva()).unwrap_err(),
        CopyError::NotForCopies
    );
    e.plugins_rest();
    wait_up(&e, &[ID]);
    assert!(
        e.plugin_states()
            .contains(&(ID.to_string(), PluginState::Running))
    );
    assert_eq!(r.store().list().len(), 1);
}

#[test]
fn a_dropped_copy_is_gone_and_can_be_made_again() {
    let r = Rig::new(&[ID]);
    let e = r.engine(true);
    r.take(&e).unwrap();
    wait_up(&e, &[ID]);
    e.plugins_drop_copy().unwrap();
    e.plugins_barrier();
    assert!(ids(&e).is_empty());
    assert!(!r.copied(ID).exists());
    assert!(!r.copy().join("plugin-copy.json").exists());
    assert!(e.plugin_fields().unwrap().list_with_generation().is_empty());
    assert!(PluginStore::open(&r.copy()).unwrap().list().is_empty());
    assert_eq!(r.take(&e).unwrap().copied, 1);
    wait_up(&e, &[ID]);
}

#[test]
fn another_store_version_says_open_dhruva_once() {
    let r = Rig::new(&[ID]);
    let c = rusqlite::Connection::open(r.dhruva().join("plugins.sqlite")).unwrap();
    c.pragma_update(None, "user_version", 2).unwrap();
    drop(c);
    let e = r.engine(true);
    assert_eq!(r.take(&e).unwrap_err(), CopyError::OpenDhruvaOnce);
}

#[test]
fn killed_half_way_the_next_copy_is_whole() {
    let r = Rig::new(&[ID, SECOND]);
    let e = r.engine(true);
    let n = AtomicUsize::new(0);
    *r.hook.lock().unwrap() = Some(Box::new(move |_, _| {
        assert!(n.fetch_add(1, Ordering::SeqCst) < 3, "killed here");
    }));
    assert!(catch_unwind(AssertUnwindSafe(|| r.take(&e))).is_err());
    drop(e);
    *r.hook.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let e = r.engine(true);
    e.plugins_barrier();
    assert!(ids(&e).is_empty(), "a half copy runs nothing");
    assert_eq!(r.take(&e).unwrap().copied, 2);
    wait_up(&e, &[ID, SECOND]);
    assert_eq!(done(&e, SECOND, "field")["value"], 100000.0);
}

#[test]
fn a_failed_copy_leaves_nothing_running_and_nothing_answering() {
    let r = Rig::new(&[ID]);
    let e = r.engine(true);
    r.take(&e).unwrap();
    wait_up(&e, &[ID]);
    assert!(!e.forecasts_on_hand().is_empty());
    let version = |v: Option<i64>| {
        let c = rusqlite::Connection::open(r.dhruva().join("plugins.sqlite")).unwrap();
        let old: i64 = c
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        if let Some(v) = v {
            c.pragma_update(None, "user_version", v).unwrap();
        }
        old
    };
    let good = version(Some(2));
    assert_eq!(r.take(&e).unwrap_err(), CopyError::OpenDhruvaOnce);
    e.plugins_barrier();
    assert!(ids(&e).is_empty());
    assert!(
        !e.plugin_states()
            .iter()
            .any(|s| s.1 == PluginState::Running)
    );
    assert!(e.forecasts_on_hand().is_empty());
    assert_eq!(
        e.assist_start(APP, ID, "echo", "{}"),
        Err(AssistRefused::NotRunning)
    );
    version(Some(good));
    assert_eq!(r.take(&e).unwrap().unchanged, 1);
    wait_up(&e, &[ID]);
}

#[test]
fn the_copy_refuses_a_plugins_own_fetch_file_picker_and_proposal() {
    let r = Rig::new(&[ID]);
    std::fs::write(r.folder(ID).join("data/reach"), "x").unwrap();
    let manifest = r.folder(ID).join("plugin.toml");
    let text = std::fs::read_to_string(&manifest).unwrap().replace(
        "[files]\n",
        "[permissions]\nnetwork = \"A reason\"\n[network]\nhosts = [\"nowhere.invalid\"]\n[files]\n",
    );
    std::fs::write(&manifest, text).unwrap();
    let e = r.engine(true);
    r.take(&e).unwrap();
    wait_up(&e, &[ID]);
    // As if the copy's store had gone wrong: all of it is allowed there.
    e.plugins_rest();
    let copy = PluginStore::open(&r.copy()).unwrap();
    copy.upsert(&row(ID)).unwrap();
    copy.set_internet_on(true).unwrap();
    assert_eq!(r.take(&e).unwrap().unchanged, 1);
    wait_up(&e, &[ID]);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = logs.clone();
    e.plugin_set_log_sink(Arc::new(move |l: &str| {
        sink.lock().unwrap().push(l.to_string())
    }));
    e.plugin_ui(ID, "main", "go", UiAction::Press).unwrap();
    let said = || {
        let logs = logs.lock().unwrap();
        logs.iter().find(|l| l.contains("reach ")).cloned()
    };
    wait_until("the plugin tried", || said().is_some());
    let said = said().unwrap();
    for name in ["fetch", "pick_file", "propose"] {
        assert!(
            said.contains(&format!("\"{name}\":\"NotAllowed\"")),
            "{said}"
        );
    }
    assert!(e.drafts().is_empty());
}

/// Free space the copy must leave, so its plugins run (the supervisor's).
const LEFT_FREE: u64 = 768 << 20;

fn free_space(e: &Engine, bytes: &Arc<AtomicU64>) {
    let bytes = bytes.clone();
    e.plugin_set_free_space(Arc::new(move || bytes.load(Ordering::SeqCst)));
}

/// A plugin with a large file of its own.
fn with_large_file(r: &Rig, len: usize) {
    let mut big = row(ID);
    big.storage_bytes = 16 << 20;
    r.store().upsert(&big).unwrap();
    std::fs::write(r.folder(ID).join("data/large"), vec![1u8; len]).unwrap();
}

#[test]
fn a_copy_leaves_room_for_the_plugins_to_run() {
    let r = Rig::new(&[ID]);
    with_large_file(&r, 4 << 20);
    let e = r.engine(true);
    let need = Engine::plugins_bytes_to_copy(&r.dhruva());
    let free = Arc::new(AtomicU64::new(LEFT_FREE + need - 1));
    free_space(&e, &free);
    assert_eq!(r.take(&e).unwrap_err(), CopyError::NoSpace);
    assert!(!r.copied(ID).exists());
    free.store(LEFT_FREE + need, Ordering::SeqCst);
    assert_eq!(r.take(&e).unwrap().copied, 1);
    wait_up(&e, &[ID]);
    // What the old copy gives back counts.
    std::fs::write(r.folder(ID).join("data/large"), vec![2u8; 4 << 20]).unwrap();
    free.store(LEFT_FREE + (1 << 20), Ordering::SeqCst);
    let after = free.clone();
    // Short at first; once the old files are gone, the disk has them.
    let at_first = AtomicBool::new(true);
    e.plugin_set_free_space(Arc::new(move || {
        if at_first.swap(false, Ordering::SeqCst) {
            after.load(Ordering::SeqCst)
        } else {
            LEFT_FREE + need
        }
    }));
    assert_eq!(r.take(&e).unwrap().copied, 1);
}

#[test]
fn a_disk_that_fills_during_the_copy_stops_it() {
    let r = Rig::new(&[ID]);
    let e = r.engine(true);
    let free = Arc::new(AtomicU64::new(u64::MAX));
    free_space(&e, &free);
    let full = free.clone();
    *r.hook.lock().unwrap() = Some(Box::new(move |_, _| {
        full.store(LEFT_FREE - 1, Ordering::SeqCst);
    }));
    assert_eq!(r.take(&e).unwrap_err(), CopyError::NoSpace);
    assert!(!r.copied(ID).exists());
    assert!(!r.copy().join("plugin-copy.json").exists());
}

#[test]
fn a_copy_that_takes_too_long_ends() {
    let mut r = Rig::new(&[ID]);
    r.within = Some(Duration::from_millis(500));
    let e = r.engine(true);
    *r.hook.lock().unwrap() = Some(Box::new(|_, _| {
        std::thread::sleep(Duration::from_millis(600));
    }));
    assert_eq!(
        r.take(&e).unwrap_err(),
        CopyError::Failed(TOO_SLOW_TEXT.into())
    );
    assert!(!r.copied(ID).exists());
    *r.hook.lock().unwrap() = None;
    assert_eq!(r.take(&e).unwrap().copied, 1);
}

#[test]
fn a_copy_can_be_stopped_inside_a_large_file() {
    let r = Rig::new(&[ID]);
    with_large_file(&r, 4 << 20);
    let e = Arc::new(r.engine(true));
    let copied = Arc::new(Mutex::new(Vec::new()));
    let seen = copied.clone();
    *r.hook.lock().unwrap() = Some(Box::new(move |_, name| {
        seen.lock().unwrap().push(name.to_string());
    }));
    // The free space is looked at before each piece: stop at the third look
    // of `data/large`, the second file.
    let looks = AtomicUsize::new(0);
    let engine = Arc::downgrade(&e);
    e.plugin_set_free_space(Arc::new(move || {
        // The room for all, `data/forecast-a` and its one piece, `data/large`
        // and then its first piece.
        if looks.fetch_add(1, Ordering::SeqCst) == 4
            && let Some(e) = engine.upgrade()
        {
            e.plugins_stop_copy();
        }
        u64::MAX
    }));
    assert_eq!(
        r.take(&e).unwrap_err(),
        CopyError::Failed(STOPPED_TEXT.into())
    );
    assert_eq!(*copied.lock().unwrap(), ["data/forecast-a"]);
    assert!(!r.copied(ID).exists());
    // The stop was for that copy only.
    assert_eq!(r.take(&e).unwrap().copied, 1);
}

#[test]
fn a_newer_dhruva_says_so() {
    let r = Rig::new(&[ID]);
    let c = rusqlite::Connection::open(r.dhruva().join("plugins.sqlite")).unwrap();
    c.pragma_update(None, "user_version", 4).unwrap();
    drop(c);
    let e = r.engine(true);
    assert_eq!(
        r.take(&e).unwrap_err(),
        CopyError::Failed(NEWER_TEXT.into())
    );
}

#[test]
fn a_plugin_the_copy_turned_off_is_named() {
    let r = Rig::new(&[ID, SECOND]);
    let e = r.engine(true);
    r.take(&e).unwrap();
    wait_up(&e, &[ID, SECOND]);
    // As the copy's engine leaves a plugin it struck off.
    let copy = PluginStore::open(&r.copy()).unwrap();
    let mut off = copy.get(ID).unwrap().unwrap();
    off.on = false;
    copy.upsert(&off).unwrap();
    let got = r.take(&e).unwrap();
    assert_eq!((got.copied, got.unchanged), (0, 1));
    assert_eq!(got.skipped.len(), 1);
    assert_eq!(got.skipped[0].0, ID);
    assert!(got.skipped[0].1.contains("turned off"), "{:?}", got.skipped);
}

#[test]
fn a_file_just_changed_is_looked_at_again() {
    let r = Rig::new(&[ID]);
    let e = r.engine(true);
    let file = r.folder(ID).join("data/forecast-a");
    let stop = Arc::new(AtomicBool::new(false));
    let writer = std::thread::spawn({
        let (stop, file) = (stop.clone(), file.clone());
        move || {
            while !stop.load(Ordering::SeqCst) {
                std::fs::write(&file, "100000").unwrap();
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
    let got = r.take(&e);
    stop.store(true, Ordering::SeqCst);
    writer.join().unwrap();
    assert_eq!(got.unwrap_err(), CopyError::Changed);
    // Left alone, it is waited for.
    let from = Instant::now();
    std::fs::write(&file, "100000").unwrap();
    assert_eq!(r.take(&e).unwrap().copied, 1);
    assert!(from.elapsed() >= Duration::from_secs(2));
}

#[test]
fn a_link_in_place_of_the_folder_or_the_database_is_refused() {
    for name in ["plugins", "plugins.sqlite"] {
        let r = Rig::new(&[ID]);
        let real = r.dir.path().join("elsewhere");
        for helper in ["plugins.sqlite-wal", "plugins.sqlite-shm"] {
            let _ = std::fs::remove_file(r.dhruva().join(helper));
        }
        std::fs::rename(r.dhruva().join(name), &real).unwrap();
        symlink(&real, r.dhruva().join(name)).unwrap();
        let e = r.engine(true);
        let got = r.take(&e);
        assert!(matches!(got, Err(CopyError::Failed(_))), "{name}: {got:?}");
        assert!(!r.copied(ID).exists(), "{name}");
    }
}

#[test]
fn settings_that_cannot_be_read_are_an_error() {
    let r = Rig::new(&[ID]);
    let c = rusqlite::Connection::open(r.dhruva().join("plugins.sqlite")).unwrap();
    c.execute("UPDATE plugin_settings SET json = X'00ff'", [])
        .unwrap();
    drop(c);
    let e = r.engine(true);
    let got = r.take(&e);
    assert!(matches!(got, Err(CopyError::Failed(_))), "{got:?}");
}
