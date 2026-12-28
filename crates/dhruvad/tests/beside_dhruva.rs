// SPDX-License-Identifier: GPL-3.0-or-later

//! Dhruva starts and restores its anchor watch whatever its MCP server is
//! doing with a copy of the plugins: the built `dhruvad`, the built plugin
//! host and the real `assist-probe` plugin, beside an engine that stands for
//! Dhruva. Needs `scripts/build-plugins.sh` and
//! `cargo build -p dhruva-plugin-host`.
//!
//! One test at a time, so that the start times are of one run each. A start
//! beside the server is compared with starts alone, taken in turn with it.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use chrono::Utc;
use dhruva_ai_tools::gate::{Allow, AppKey, Grants, PluginGrant};
use dhruva_core::LatLon;
use dhruva_engine::plugins::{PluginState, ProcessLauncher};
use dhruva_engine::{
    AnchorState, Engine, EngineConfig, FixSource, HostKind, InstallSource, InstalledPlugin,
    PluginStore, PositionFix,
};
use dhruva_plugin_protocol::Permission;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::*;

/// Long, for the first compile of the component and a loaded machine.
const LONG: Duration = Duration::from_secs(180);
/// How much later than alone Dhruva may be.
const SLACK: Duration = Duration::from_millis(250);
/// Starts measured each way.
const STARTS: usize = 5;
const ID: &str = "org.example.probe";
/// Files that make the copy take long enough to start Dhruva in it.
const BULK_FILES: usize = 6;
const BULK_BYTES: usize = 32 << 20;
const RADIUS_M: f64 = 40.0;
const PLACE: LatLon = LatLon { lat: 0.5, lon: 0.5 };

fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A program or plugin beside the built `dhruvad`.
fn built(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_BIN_EXE_dhruvad")).parent().unwrap();
    let path = match name.ends_with(".wasm") {
        true => dir.parent().unwrap().join("plugins").join(name),
        false => dir.join(name),
    };
    assert!(
        path.is_file(),
        "{}: run scripts/build-plugins.sh and cargo build -p dhruva-plugin-host",
        path.display()
    );
    path
}

fn wait_until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + LONG;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// Dhruva's folder: an armed anchor watch, the probe with a saved forecast
/// and `bulk` large files, and the test app let in with it switched on.
fn world(bulk: usize) -> World {
    let w = World::new();
    fs::create_dir_all(w.theirs()).unwrap();
    {
        let mut cfg = EngineConfig::new(w.theirs(), Vec::new());
        cfg.no_tides = true;
        cfg.no_tick_thread = true;
        cfg.plugins_disabled = true;
        let e = Engine::open(cfg).unwrap();
        assert!(e.wait_for_data_open(LONG));
        e.set_boat_gps(true).unwrap();
        e.push_fix(PositionFix {
            pos: PLACE,
            sog_kn: Some(0.0),
            cog_deg: None,
            accuracy_m: Some(5.0),
            time: Utc::now(),
            source: FixSource::Device,
        });
        e.arm_anchor(None, RADIUS_M).unwrap();
    }
    let folder = w.theirs().join("plugins").join(ID);
    fs::create_dir_all(folder.join("data")).unwrap();
    fs::write(folder.join("data/forecast-0"), "100000").unwrap();
    let bytes = vec![7u8; BULK_BYTES];
    for i in 0..bulk {
        fs::write(folder.join(format!("data/bulk-{i}")), &bytes).unwrap();
    }
    let wasm = fs::read(built("assist-probe.wasm")).unwrap();
    fs::write(folder.join("plugin.wasm"), &wasm).unwrap();
    fs::write(
        folder.join("plugin.toml"),
        format!(
            "id = \"{ID}\"\nname = \"Probe\"\nversion = \"1.0.0\"\napi = \"0.1.0\"\n\
             author = \"A\"\nlicence = \"MIT\"\nsource = \"https://example.org/p\"\n\
             description = \"A test.\"\n[permissions]\nnetwork = \"A reason\"\n\
             [network]\nhosts = [\"tiles.example.org\"]\n[files]\n\"plugin.wasm\" = \"{}\"\n",
            "00".repeat(32)
        ),
    )
    .unwrap();
    PluginStore::open(&w.theirs())
        .unwrap()
        .upsert(&InstalledPlugin {
            id: ID.to_string(),
            version: "1.0.0".into(),
            sha256: Sha256::digest(&wasm).into(),
            key: Some([7; 32]),
            source: InstallSource::File,
            on: true,
            granted: vec![
                Permission::Position,
                Permission::RoutesRead,
                Permission::Network,
                Permission::FieldsRead,
            ],
            revoked: vec![],
            memory_bytes: 128 << 20,
            storage_bytes: 512 << 20,
            licence: "MIT".into(),
            host: HostKind::Gpl,
            notices_muted: false,
        })
        .unwrap();

    let key = AppKey::load_or_make(&w.own(), NAME).unwrap();
    let grants = Grants::at(&w.theirs());
    let allow = Allow {
        routes: true,
        position: true,
    };
    let app = grants.add(NAME, &key.sha256(), allow).unwrap();
    let plugin = PluginGrant {
        id: ID.into(),
        key: Some(
            Sha256::digest([7u8; 32])
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        ),
        network: true,
    };
    grants.set_plugin(app.id, &[], plugin, true).unwrap();
    w
}

/// Start Dhruva, with its plugins: the engine, and how long it took until the
/// watch and the data were there. The watch must be back as soon as it is
/// open.
fn start_dhruva(w: &World) -> (Engine, Duration) {
    let mut cfg = EngineConfig::new(w.theirs(), Vec::new());
    cfg.no_tides = true;
    cfg.plugin_launcher = Some(Arc::new(ProcessLauncher::new(built("dhruva-plugin-host"))));
    let start = Instant::now();
    let e = Engine::open(cfg).unwrap();
    let state = e.anchor_state();
    assert_ne!(state, AnchorState::Disarmed, "the watch is not restored");
    assert_eq!(e.anchor_restore_error(), None);
    let watch = e.anchor_config().expect("no anchor watch");
    assert_eq!(watch.radius_m, RADIUS_M);
    assert!(e.wait_for_data_open(LONG));
    (e, start.elapsed())
}

/// How long one start of Dhruva takes. It is closed again.
fn start_time(w: &World) -> Duration {
    start_dhruva(w).1
}

fn median(mut of: Vec<Duration>) -> Duration {
    of.sort();
    of[of.len() / 2]
}

fn assert_in_time(alone: Vec<Duration>, beside: Vec<Duration>) {
    println!("alone {alone:?}\nbeside the server {beside:?}");
    let (alone, beside) = (median(alone), median(beside));
    assert!(
        beside <= alone + SLACK,
        "Dhruva starts in {beside:?} beside the server, {alone:?} alone"
    );
}

/// The plugin hosts that `server` started.
fn hosts_of(server: u32) -> Vec<u32> {
    let mut pids = Vec::new();
    for entry in fs::read_dir("/proc").unwrap().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let stat = fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
        // "pid (name) state parent ...": the name may hold spaces.
        let parent = stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().nth(1))
            .and_then(|p| p.parse::<u32>().ok());
        let cmdline = fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let program = cmdline.split(|b| *b == 0).next().unwrap_or_default();
        if parent == Some(server) && program.ends_with(b"dhruva-plugin-host") {
            pids.push(pid);
        }
    }
    pids
}

/// Kill the server, and wait for its hosts to go.
fn kill(mut server: Server) {
    let hosts = hosts_of(server.child.id());
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    wait_until("the hosts of a killed server end", || {
        hosts.iter().all(|p| {
            fs::read_to_string(format!("/proc/{p}/cmdline")).map_or(true, |c| c.is_empty())
        })
    });
}

/// The server's copy of the probe.
fn copied(w: &World) -> PathBuf {
    w.own().join("engine/plugins").join(ID)
}

/// Written once the whole copy is made.
fn copy_is_whole(w: &World) -> bool {
    w.own().join("engine/plugin-copy.json").exists()
}

fn drop_copy(w: &World) {
    match fs::remove_dir_all(w.own().join("engine")) {
        Ok(()) => {}
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::NotFound, "{e}"),
    }
}

fn run_echo(id: u64) -> Value {
    call(id, "plugin_run", json!({"plugin": ID, "tool": "echo"}))
}

/// Ask until the copied plugins answer. Returns the answer.
fn ask_ready(server: &mut Server, mut message: impl FnMut(u64) -> Value) -> String {
    let end = Instant::now() + LONG;
    for id in 100.. {
        let (text, error) = said(&server.ask(&message(id)));
        if !text.contains("Still preparing") {
            assert!(!error, "{text}");
            return text;
        }
        assert!(Instant::now() < end, "never ready: {text}");
        thread::sleep(Duration::from_millis(200));
    }
    unreachable!()
}

/// A server that has been asked about plugins and is copying them now.
fn copying(w: &World) -> Server {
    drop_copy(w);
    let mut server = w.server_with_plugins();
    server.send(&run_echo(1));
    wait_until("the copy starts", || copied(w).join("data").exists());
    server
}

impl World {
    fn server_with_plugins(&self) -> Server {
        let mut server = self.server();
        // The first answer: the server is up and has let the app in.
        let (text, error) = said(&server.ask(&call(0, "my_drafts", json!({}))));
        assert!(!error, "{text}");
        server
    }
}

#[test]
fn dhruva_starts_and_restores_its_watch_while_the_server_copies() {
    let _one = one_at_a_time();
    let w = world(BULK_FILES);
    let (mut alone, mut beside, mut in_the_copy) = (Vec::new(), Vec::new(), 0);
    start_time(&w);
    for _ in 0..STARTS {
        alone.push(start_time(&w));
        let server = copying(&w);
        in_the_copy += usize::from(!copy_is_whole(&w));
        beside.push(start_time(&w));
        kill(server);
    }
    println!("{in_the_copy} of {STARTS} starts began during the copy");
    assert!(in_the_copy > STARTS / 2, "the copy is too quick to test");
    assert_in_time(alone, beside);
}

#[test]
fn dhruva_starts_and_restores_its_watch_while_a_run_goes() {
    let _one = one_at_a_time();
    let w = world(0);
    start_time(&w);
    let mut alone: Vec<Duration> = (0..STARTS).map(|_| start_time(&w)).collect();

    let mut server = w.server_with_plugins();
    ask_ready(&mut server, run_echo);
    // It never ends and never checks: a core at work all along.
    let text = ask_ready(&mut server, |id| {
        call(id, "plugin_run", json!({"plugin": ID, "tool": "stubborn"}))
    });
    assert!(text.contains(r#""state":"running""#), "{text}");
    let beside: Vec<Duration> = (0..STARTS).map(|_| start_time(&w)).collect();
    assert_eq!(hosts_of(server.child.id()).len(), 1);
    kill(server);

    alone.extend((0..STARTS).map(|_| start_time(&w)));
    assert_in_time(alone, beside);
}

#[test]
fn dhruva_starts_after_the_server_was_killed_in_each_step() {
    let _one = one_at_a_time();
    let w = world(BULK_FILES);
    start_time(&w);

    // During the copy.
    let server = copying(&w);
    assert!(!copy_is_whole(&w), "the copy is already made");
    kill(server);
    assert!(!copy_is_whole(&w), "the server was killed after the copy");
    start_time(&w);

    // During the compile: the copy is whole, the host is up, and nothing is
    // compiled yet.
    let server = copying(&w);
    let pid = server.child.id();
    wait_until("the host starts", || {
        copy_is_whole(&w) && !hosts_of(pid).is_empty()
    });
    kill(server);
    assert!(
        !copied(&w).join("compiled.bin").exists(),
        "the server was killed after the compile"
    );
    start_time(&w);

    // During a run.
    let mut server = w.server_with_plugins();
    let text = ask_ready(&mut server, |id| {
        let args = json!({"plugin": ID, "tool": "slow", "args": {"ms": 300_000}});
        call(id, "plugin_run", args)
    });
    assert!(text.contains(r#""state":"running""#), "{text}");
    kill(server);
    let (e, _) = start_dhruva(&w);
    // And Dhruva's own plugin runs.
    wait_until("Dhruva's plugin runs", || {
        e.plugin_states()
            .iter()
            .any(|(_, s)| *s == PluginState::Running)
    });
}

/// Every file under `dir`: what it holds and when it was written.
fn files(dir: &Path) -> BTreeMap<PathBuf, ([u8; 32], SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for entry in fs::read_dir(d).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                todo.push(path);
            } else {
                let meta = fs::metadata(&path).unwrap();
                let hash = Sha256::digest(fs::read(&path).unwrap()).into();
                out.insert(path, (hash, meta.modified().unwrap()));
            }
        }
    }
    out
}

/// The pressure the forecasts give at the boat, and whose they are.
fn weather_of(e: &Engine) -> Vec<(String, Vec<f64>)> {
    e.downloaded_weather(&[(PLACE, 0)], Instant::now() + LONG)
        .map(|w| {
            w.values
                .iter()
                .map(|v| {
                    let values = v.values.iter().map(|&x| f64::from(x)).collect();
                    (v.publisher.clone(), values)
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_running_dhruva_keeps_its_forecasts_when_a_server_starts() {
    let _one = one_at_a_time();
    let w = world(0);
    let (e, _) = start_dhruva(&w);
    let expected = vec![(ID.to_string(), vec![100_000.0])];
    wait_until("Dhruva's forecast", || weather_of(&e) == expected);
    let plugins = w.theirs().join("plugins");
    // Dhruva keeps its own compiled plugin, written after the load.
    wait_until("Dhruva's compile cache", || {
        plugins.join(ID).join("compiled.bin").exists()
    });
    let before = files(&plugins);

    let mut server = w.server_with_plugins();
    // Answered by a copy, not by Dhruva's own plugin.
    let text = ask_ready(&mut server, |id| {
        call(id, "plugin_run", json!({"plugin": ID, "tool": "field"}))
    });
    assert!(text.contains("Dhruva is closed."), "{text}");
    assert!(text.contains(r#""value":100000.0"#), "{text}");

    assert_eq!(weather_of(&e), expected);
    assert_eq!(files(&plugins), before);
    assert_ne!(e.anchor_state(), AnchorState::Disarmed);
    kill(server);
    assert_eq!(weather_of(&e), expected);
}

#[test]
fn the_server_never_opens_the_safety_file_with_plugins_on() {
    use rustix::fs::inotify;
    use std::os::unix::fs::PermissionsExt;

    let _one = one_at_a_time();
    let w = world(0);
    let safety = w.theirs().join("dhruva-safety.sqlite");
    assert!(safety.exists());
    // Root ignores the mode, so also watch for any open of the file.
    let watch = inotify::init(inotify::CreateFlags::NONBLOCK).unwrap();
    inotify::add_watch(&watch, &safety, inotify::WatchFlags::OPEN).unwrap();
    let mode = fs::metadata(&safety).unwrap().permissions();
    fs::set_permissions(&safety, fs::Permissions::from_mode(0o000)).unwrap();
    let mut buf = [std::mem::MaybeUninit::uninit(); 512];
    let mut opened = || {
        inotify::Reader::new(&watch, &mut buf)
            .next()
            .map(|_| ())
            .is_ok()
    };

    let mut server = w.server_with_plugins();
    let listed = ask_ready(&mut server, |id| call(id, "plugin_tools", json!({})));
    assert!(listed.contains(ID), "{listed}");
    ask_ready(&mut server, |id| {
        call(id, "plugin_run", json!({"plugin": ID, "tool": "field"}))
    });
    ask_ready(&mut server, |id| {
        let point = json!({"lat_deg": PLACE.lat, "lon_deg": PLACE.lon});
        call(id, "weather", json!({"point": point}))
    });
    let (status, errors) = server.close(LONG);
    assert!(status.success(), "{errors}");
    assert!(!opened(), "the safety file was opened");

    // The watch does see an open.
    fs::set_permissions(&safety, mode).unwrap();
    fs::File::open(&safety).unwrap();
    assert!(opened());
}
