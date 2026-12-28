// SPDX-License-Identifier: GPL-3.0-or-later

//! The MCP server's engine running a copy of Dhruva's plugins while Dhruva is
//! closed: the real plugin host program and the real `assist-probe` plugin.
//! Needs `scripts/build-plugins.sh` and `cargo build -p dhruva-plugin-host`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use chrono::Utc;
use dhruva_ai_tools::reader::{PluginsNotReady, Reader, ReaderConfig, ReaderHooks};
use dhruva_core::{Bounds, LatLon};
use dhruva_engine::plugins::PluginState;
use dhruva_engine::plugins::assist::AssistState;
use dhruva_engine::{
    AnchorState, Engine, EngineConfig, FixSource, HostKind, InstallSource, InstalledPlugin,
    MobState, PluginStore, PositionFix,
};
use dhruva_plugin_protocol::Permission;
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use uuid::Uuid;

/// Long, for the first compile of the component and a loaded machine.
const WAIT: Duration = Duration::from_secs(180);
const ID: &str = "org.example.probe";
const APP: Uuid = Uuid::from_u128(1);
/// The folder a server child process works in.
const SERVER_CHILD: &str = "DHRUVA_TEST_SERVER_DIR";

const PERMS: [Permission; 4] = [
    Permission::Position,
    Permission::RoutesRead,
    Permission::Network,
    Permission::FieldsRead,
];

fn target() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target")
}

fn wasm() -> Vec<u8> {
    let path = target().join("plugins/assist-probe.wasm");
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Run scripts/build-plugins.sh first.",
            path.display()
        )
    })
}

/// The built plugin host, in a folder above this test program.
fn host_program() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join("dhruva-plugin-host"))
        .find(|p| p.is_file())
        .expect("run cargo build -p dhruva-plugin-host first")
}

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn closed() -> bool {
    false
}

/// Dhruva's data folder with the probe installed, the server's folder, and a
/// link to the host program, so that this test's hosts can be told apart.
struct Rig {
    dir: PathBuf,
    _temp: Option<TempDir>,
}

impl Rig {
    /// The probe with this many saved forecasts.
    fn new(forecasts: usize) -> Rig {
        let temp = TempDir::new().unwrap();
        let rig = Rig {
            dir: temp.path().to_path_buf(),
            _temp: Some(temp),
        };
        symlink(host_program(), rig.host()).unwrap();
        let folder = rig.folder();
        std::fs::create_dir_all(folder.join("data")).unwrap();
        for i in 0..forecasts {
            let value = 100_000 + i;
            std::fs::write(folder.join(format!("data/forecast-{i}")), value.to_string()).unwrap();
        }
        let wasm = wasm();
        std::fs::write(folder.join("plugin.wasm"), &wasm).unwrap();
        std::fs::write(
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
        rig.store()
            .upsert(&InstalledPlugin {
                id: ID.to_string(),
                version: "1.0.0".into(),
                sha256: Sha256::digest(&wasm).into(),
                key: Some([7; 32]),
                source: InstallSource::File,
                on: true,
                granted: PERMS.to_vec(),
                revoked: vec![],
                memory_bytes: 128 << 20,
                storage_bytes: 1 << 20,
                licence: "MIT".into(),
                host: HostKind::Gpl,
                notices_muted: false,
            })
            .unwrap();
        rig
    }

    fn dhruva(&self) -> PathBuf {
        self.dir.join("dhruva")
    }

    fn folder(&self) -> PathBuf {
        self.dhruva().join("plugins").join(ID)
    }

    fn store(&self) -> PluginStore {
        PluginStore::open(&self.dhruva()).unwrap()
    }

    fn host(&self) -> PathBuf {
        self.dir.join("dhruva-plugin-host")
    }

    /// The plugin's files in the server's copy.
    fn copied_data(&self) -> PathBuf {
        self.dir.join("own/engine/plugins").join(ID).join("data")
    }

    fn config(&self) -> ReaderConfig {
        ReaderConfig {
            own_dir: self.dir.join("own"),
            dhruva_data: Some(self.dhruva()),
            charts: Vec::new(),
            tides: Vec::new(),
            plugin_host: Some(self.host()),
        }
    }

    fn reader(&self) -> Reader {
        Reader::new(self.config())
    }

    /// The running hosts of this rig.
    fn hosts(&self) -> Vec<u32> {
        let mut pids = Vec::new();
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
            let mut args = cmdline.split(|b| *b == 0);
            if args.next() == Some(self.host().as_os_str().as_encoded_bytes())
                && args.next() == Some(b"--fd")
            {
                pids.push(pid);
            }
        }
        pids
    }
}

/// Ask until the plugins are ready.
fn ready(r: &Reader) {
    let end = Instant::now() + WAIT;
    loop {
        match r.plugins_ready(&closed, WAIT) {
            Ok(_) => return,
            Err(PluginsNotReady::Preparing) => assert!(Instant::now() < end, "never ready"),
            Err(other) => panic!("{other:?}"),
        }
    }
}

fn refused(r: &Reader) -> String {
    match r.plugins_ready(&closed, WAIT) {
        Err(PluginsNotReady::None(text)) => text,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn datasets(e: &Engine) -> BTreeSet<String> {
    e.plugin_fields()
        .unwrap()
        .list_with_generation()
        .into_iter()
        .map(|(f, _)| f.meta.dataset)
        .collect()
}

fn run(r: &Reader, tool: &str) -> serde_json::Value {
    let id = r
        .with_plugins(|e| e.assist_start(APP, ID, tool, "{}"))
        .unwrap()
        .unwrap_or_else(|e| panic!("{tool}: {e:?}"));
    let state = || r.with_plugins(|e| e.assist_state(APP, id)).unwrap();
    wait_until("the run ends", || {
        !matches!(state(), AssistState::Running { .. })
    });
    match state() {
        AssistState::Done(v) => v,
        other => panic!("{tool}: {other:?}"),
    }
}

/// Name, size and times of every file under `dir`; SQLite's helpers aside.
fn all_files(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let path = e.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with("-wal") || name.ends_with("-shm") {
                continue;
            }
            if path.is_dir() {
                todo.push(path);
            } else {
                let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
                out.insert(path.clone(), (std::fs::read(&path).unwrap(), modified));
            }
        }
    }
    out
}

#[test]
fn weather_and_a_tool_answer_with_dhruva_closed() {
    let rig = Rig::new(1);
    let before = all_files(&rig.dhruva());
    let r = rig.reader();
    assert!(r.with_plugins(|_| ()).is_none(), "nothing before the copy");
    let start = Utc::now();
    let taken = loop {
        match r.plugins_ready(&closed, WAIT) {
            Err(PluginsNotReady::Preparing) => {}
            other => break other.unwrap(),
        }
    };
    assert!(taken >= start && taken <= Utc::now());
    assert!(!r.forecasts_incomplete());
    let at = LatLon { lat: 0.5, lon: 0.5 };
    let weather = r
        .with_plugins(|e| e.downloaded_weather(&[(at, 0)], Instant::now() + WAIT))
        .unwrap()
        .unwrap();
    assert_eq!(weather.values.len(), 1);
    assert_eq!(weather.values[0].values, [100_000.0]);
    assert_eq!(weather.values[0].publisher, ID);
    assert_eq!(run(&r, "field")["value"], 100_000.0);
    // Asked again with nothing changed: the same plugins, at once.
    let again = Instant::now();
    r.plugins_ready(&closed, WAIT).unwrap();
    assert!(
        again.elapsed() < Duration::from_secs(3),
        "{:?}",
        again.elapsed()
    );
    // The host gives way to Dhruva when memory runs out.
    let hosts = rig.hosts();
    assert_eq!(hosts.len(), 1);
    let score = std::fs::read_to_string(format!("/proc/{}/oom_score_adj", hosts[0])).unwrap();
    assert!(score.trim().parse::<i32>().unwrap() >= 500, "{score}");
    assert_eq!(all_files(&rig.dhruva()), before);
}

#[test]
fn what_dhruva_changes_is_seen_at_the_next_question() {
    let rig = Rig::new(1);
    let r = rig.reader();
    ready(&r);
    let switch = |on| {
        let store = rig.store();
        let mut row = store.get(ID).unwrap().unwrap();
        row.on = on;
        store.upsert(&row).unwrap();
    };
    switch(false);
    assert_eq!(refused(&r), "No plugin is on in Dhruva.");
    assert!(r.with_plugins(|_| ()).is_none());
    assert!(!rig.copied_data().exists());
    switch(true);
    ready(&r);
    assert_eq!(run(&r, "field")["value"], 100_000.0);
}

#[test]
fn forecasts_put_back_late_are_waited_for() {
    let rig = Rig::new(6);
    let r = rig.reader();
    // The probe puts back one at start and one for each event.
    let mut preparing = 0;
    loop {
        match r.plugins_ready(&closed, Duration::from_millis(500)) {
            Err(PluginsNotReady::Preparing) => {
                preparing += 1;
                assert!(r.with_plugins(|_| ()).is_none());
                assert!(preparing < 360, "never ready");
            }
            other => {
                other.unwrap();
                break;
            }
        }
    }
    assert!(preparing > 0);
    let want: BTreeSet<String> = (0..6).map(|i| format!("forecast-{i}")).collect();
    assert_eq!(r.with_plugins(datasets).unwrap(), want);
    assert!(!r.forecasts_incomplete());
}

#[test]
fn a_list_that_keeps_changing_is_not_waited_for() {
    let rig = Rig::new(9);
    let r = rig.reader();
    ready(&r);
    // One at start, and one for each of six tellings.
    assert_eq!(r.with_plugins(datasets).unwrap().len(), 7);
    assert!(r.forecasts_incomplete());
}

#[test]
fn dhruva_opening_during_the_copy_sends_the_question_to_dhruva() {
    let rig = Rig::new(1);
    let r = rig.reader();
    // Open already: nothing is copied.
    assert_eq!(
        r.plugins_ready(&|| true, WAIT),
        Err(PluginsNotReady::DhruvaIsOpen)
    );
    assert!(!rig.copied_data().exists());
    // Closed before the copy, open after it.
    let asked = AtomicUsize::new(0);
    let open = || asked.fetch_add(1, Ordering::SeqCst) > 0;
    let got = loop {
        match r.plugins_ready(&open, WAIT) {
            Err(PluginsNotReady::Preparing) => asked.store(0, Ordering::SeqCst),
            other => break other,
        }
    };
    assert_eq!(got, Err(PluginsNotReady::DhruvaIsOpen));
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    assert!(r.with_plugins(|_| ()).is_none());
}

#[test]
fn a_chart_question_starts_no_plugin_host() {
    let rig = Rig::new(1);
    let r = rig.reader();
    assert_eq!(r.ready(WAIT), Ok(()));
    let world = Bounds {
        south: 0.0,
        west: 0.0,
        north: 1.0,
        east: 1.0,
    };
    r.list_stations(world, 10).unwrap();
    r.with_plugins(|_| ());
    assert!(rig.hosts().is_empty());
    assert!(!rig.copied_data().exists());
    // The check of the machine code is a run of the program too.
    ready(&r);
    assert_eq!(rig.hosts().len(), 1);
}

/// Run as a process of its own by the test below.
#[test]
#[ignore = "a helper of the_host_goes_after_ten_idle_minutes_and_when_the_server_is_killed"]
fn server_child() {
    let Some(dir) = std::env::var_os(SERVER_CHILD) else {
        return;
    };
    let rig = Rig {
        dir: dir.into(),
        _temp: None,
    };
    let r = rig.reader();
    ready(&r);
    println!("\nplugins are up");
    loop {
        std::thread::park();
    }
}

#[test]
fn the_host_goes_after_ten_idle_minutes_and_when_the_server_is_killed() {
    let rig = Rig::new(1);
    let hooks = ReaderHooks {
        idle: Some(Duration::from_secs(2)),
        ..ReaderHooks::default()
    };
    let r = Reader::with_hooks(rig.config(), hooks);
    ready(&r);
    assert_eq!(rig.hosts().len(), 1);
    // In use: it stays past the time.
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(500));
        assert!(r.with_plugins(|_| ()).is_some());
    }
    wait_until("the host ends when idle", || rig.hosts().is_empty());
    assert!(r.with_plugins(|_| ()).is_none());
    // The next question starts it again.
    ready(&r);
    assert_eq!(run(&r, "field")["value"], 100_000.0);
    drop(r);
    wait_until("the host ends with the reader", || rig.hosts().is_empty());

    let mut server = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "server_child", "--ignored", "--nocapture"])
        .env(SERVER_CHILD, &rig.dir)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
    let up = lines.any(|l| l.unwrap() == "plugins are up");
    let hosts = rig.hosts();
    server.kill().unwrap();
    server.wait().unwrap();
    assert!(up);
    assert_eq!(hosts.len(), 1);
    wait_until("the host ends with the server", || rig.hosts().is_empty());
}

/// The inodes of every TCP and UDP socket of this machine.
fn ip_sockets() -> BTreeSet<String> {
    ["tcp", "tcp6", "udp", "udp6"]
        .iter()
        .filter_map(|n| std::fs::read_to_string(format!("/proc/net/{n}")).ok())
        .flat_map(|text| {
            text.lines()
                .skip(1)
                .filter_map(|l| l.split_whitespace().nth(9).map(str::to_string))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The inodes of the sockets a process holds.
fn sockets_of(pid: u32) -> Vec<String> {
    std::fs::read_dir(format!("/proc/{pid}/fd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_link(e.path()).ok())
        .filter_map(|l| {
            let l = l.to_string_lossy();
            Some(l.strip_prefix("socket:[")?.strip_suffix(']')?.to_string())
        })
        .collect()
}

#[test]
fn no_network_socket_with_a_network_plugin_running() {
    let rig = Rig::new(2);
    // The probe then also tries the internet at start and on each event.
    std::fs::write(rig.folder().join("data/fetch-too"), "").unwrap();
    let r = rig.reader();
    let pids = std::sync::Mutex::new(vec![std::process::id()]);
    let none_open = || {
        let ip = ip_sockets();
        for pid in pids.lock().unwrap().iter() {
            for socket in sockets_of(*pid) {
                assert!(!ip.contains(&socket), "process {pid} has a network socket");
            }
        }
    };
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                let hosts = rig.hosts();
                pids.lock().unwrap().extend(hosts);
                none_open();
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        ready(&r);
        let tried = run(&r, "touch");
        assert_eq!(tried["fetch"], "NotAllowed", "{tried}");
        done.store(true, Ordering::SeqCst);
    });
    pids.lock().unwrap().extend(rig.hosts());
    assert!(pids.lock().unwrap().len() > 1);
    none_open();
    for name in ["tried-init", "tried-event"] {
        let got = std::fs::read_to_string(rig.copied_data().join(name)).unwrap();
        assert_eq!(got, "HostError::NotAllowed", "{name}");
    }
}

#[test]
fn an_armed_watch_and_a_mob_are_not_restored_with_plugins_on() {
    let rig = Rig::new(1);
    {
        let mut cfg = EngineConfig::new(rig.dhruva(), Vec::new());
        cfg.no_tick_thread = true;
        cfg.plugins_disabled = true;
        let e = Engine::open(cfg).unwrap();
        assert!(e.wait_for_data_open(WAIT));
        e.set_boat_gps(true).unwrap();
        e.push_fix(PositionFix {
            pos: LatLon {
                lat: 40.02,
                lon: -73.95,
            },
            sog_kn: Some(0.0),
            cog_deg: None,
            accuracy_m: Some(5.0),
            time: Utc::now(),
            source: FixSource::Device,
        });
        e.arm_anchor(None, 50.0).unwrap();
        e.mark_mob();
    }
    let before = all_files(&rig.dhruva());
    let r = rig.reader();
    ready(&r);
    assert_eq!(
        r.safety_state_for_tests(),
        Some((AnchorState::Disarmed, None, MobState::Inactive))
    );
    assert_eq!(all_files(&rig.dhruva()), before);
}

#[test]
fn no_host_no_dhruva_and_plugins_off_are_each_said() {
    let rig = Rig::new(1);
    let no_host = "The plugin host was not found, so plugins can't run while Dhruva is closed.";
    for plugin_host in [None, Some(rig.dir.join("gone"))] {
        let r = Reader::new(ReaderConfig {
            plugin_host,
            ..rig.config()
        });
        assert_eq!(refused(&r), no_host);
    }
    let r = Reader::new(ReaderConfig {
        dhruva_data: Some(rig.dir.join("nowhere")),
        ..rig.config()
    });
    assert_eq!(
        refused(&r),
        "Dhruva's folder was not found, so there are no plugins to run."
    );
    rig.store().set_master_on(false).unwrap();
    let r = rig.reader();
    assert_eq!(refused(&r), "No plugin is on in Dhruva.");
    assert!(rig.hosts().is_empty());
}

#[test]
fn too_little_space_is_said_and_charts_still_work() {
    let rig = Rig::new(1);
    let hooks = ReaderHooks {
        // Room for the spare 1 GiB and no more.
        free_bytes: Some(|_| Ok((1 << 30) + 100)),
        ..ReaderHooks::default()
    };
    let r = Reader::with_hooks(rig.config(), hooks);
    assert_eq!(refused(&r), "Not enough free space to prepare the plugins.");
    assert!(!rig.copied_data().exists());
    assert_eq!(r.ready(WAIT), Ok(()));
    assert!(r.safety_state_for_tests().is_some());
}

#[test]
fn a_copy_that_fails_is_not_answered_from() {
    let rig = Rig::new(1);
    let r = rig.reader();
    ready(&r);
    rusqlite::Connection::open(rig.dhruva().join("plugins.sqlite"))
        .unwrap()
        .pragma_update(None, "user_version", 2)
        .unwrap();
    assert_eq!(refused(&r), "Open Dhruva once, then ask again.");
    assert!(r.with_plugins(|_| ()).is_none());
    wait_until("the old plugins are stopped", || rig.hosts().is_empty());
}

#[test]
fn a_dropped_copy_is_gone_and_is_made_again() {
    let rig = Rig::new(1);
    let r = rig.reader();
    ready(&r);
    r.drop_plugin_copy();
    assert!(r.with_plugins(|_| ()).is_none());
    assert!(!rig.copied_data().exists());
    wait_until("the host ends", || rig.hosts().is_empty());
    ready(&r);
    assert_eq!(run(&r, "field")["value"], 100_000.0);
    r.with_plugins(|e| {
        assert!(
            e.plugin_states()
                .iter()
                .any(|(_, s)| *s == PluginState::Running)
        )
    })
    .unwrap();
    drop(r);
    // A server that never ran a plugin deletes what an earlier one left.
    assert!(rig.copied_data().exists());
    rig.reader().drop_plugin_copy();
    assert!(!rig.copied_data().exists());
}

/// A server that ended with its plugins running (it was killed, or the app
/// closed it) left a copy with the plugins on.
#[test]
fn a_new_server_starts_no_host_for_the_copy_an_earlier_one_left() {
    let rig = Rig::new(1);
    let r = rig.reader();
    ready(&r);
    drop(r);
    wait_until("the host ends with the reader", || rig.hosts().is_empty());
    let r = rig.reader();
    assert_eq!(r.ready(WAIT), Ok(()));
    let world = Bounds {
        south: 0.0,
        west: 0.0,
        north: 1.0,
        east: 1.0,
    };
    r.list_stations(world, 10).unwrap();
    // A host is started on a thread of its own: give it time to show.
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        assert!(rig.hosts().is_empty(), "a chart question started a host");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn settling_is_timed_from_when_all_has_loaded() {
    let rig = Rig::new(9);
    let hooks = ReaderHooks {
        settle_within: Some(Duration::from_millis(1)),
        ..ReaderHooks::default()
    };
    let r = Reader::with_hooks(rig.config(), hooks);
    // Loading takes far longer than a millisecond: it is not cut off.
    ready(&r);
    assert!(r.forecasts_incomplete());
    // It was told its settings before the time was up.
    assert!(r.with_plugins(datasets).unwrap().len() >= 2);
}

#[test]
fn an_unchanged_copy_needs_no_free_space() {
    static FULL: AtomicBool = AtomicBool::new(false);
    let rig = Rig::new(1);
    let hooks = ReaderHooks {
        free_bytes: Some(|_| {
            Ok(if FULL.load(Ordering::SeqCst) {
                100
            } else {
                u64::MAX
            })
        }),
        ..ReaderHooks::default()
    };
    let r = Reader::with_hooks(rig.config(), hooks);
    ready(&r);
    FULL.store(true, Ordering::SeqCst);
    ready(&r);
    // Something new to write: the room is asked for again.
    std::fs::write(rig.folder().join("data/more"), "1").unwrap();
    assert_eq!(
        loop {
            match r.plugins_ready(&closed, WAIT) {
                Err(PluginsNotReady::Preparing) => {}
                other => break other.map(|_| ()),
            }
        },
        Err(PluginsNotReady::None(
            "Not enough free space to prepare the plugins.".into()
        ))
    );
}

#[test]
fn a_panic_while_copying_leaves_no_host() {
    static PANIC: AtomicBool = AtomicBool::new(true);
    let rig = Rig::new(1);
    let hooks = ReaderHooks {
        after_copy: Some(|| {
            if PANIC.swap(false, Ordering::SeqCst) {
                // The hosts have been asked to start: let one.
                std::thread::sleep(Duration::from_millis(500));
                panic!("as asked");
            }
        }),
        ..ReaderHooks::default()
    };
    let r = Reader::with_hooks(rig.config(), hooks);
    assert_eq!(refused(&r), "The plugins did not start.");
    wait_until("the host ends", || rig.hosts().is_empty());
    assert!(r.with_plugins(|_| ()).is_none());
    ready(&r);
}

#[test]
fn a_newer_dhruva_is_said_in_its_own_words() {
    let rig = Rig::new(1);
    let r = rig.reader();
    ready(&r);
    rusqlite::Connection::open(rig.dhruva().join("plugins.sqlite"))
        .unwrap()
        .pragma_update(None, "user_version", 1000)
        .unwrap();
    assert_eq!(
        refused(&r),
        "Dhruva is newer than its MCP server. Restart this computer or update."
    );
}

/// A copy that is under way: it waits for a file just written to be old
/// enough.
fn copying(rig: &Rig) -> Reader {
    let r = rig.reader();
    assert_eq!(r.ready(WAIT), Ok(()));
    std::fs::write(rig.folder().join("data/just-written"), "1").unwrap();
    assert_eq!(
        r.plugins_ready(&closed, Duration::from_millis(300)),
        Err(PluginsNotReady::Preparing)
    );
    r
}

#[test]
fn a_copy_is_stopped_when_dhruva_opens() {
    let rig = Rig::new(1);
    let r = copying(&rig);
    assert_eq!(
        r.plugins_ready(&|| true, WAIT),
        Err(PluginsNotReady::DhruvaIsOpen)
    );
    std::thread::sleep(Duration::from_secs(4));
    assert!(!rig.copied_data().join("just-written").exists());
    assert!(rig.hosts().is_empty());
}

#[test]
fn a_copy_is_stopped_when_the_reader_closes() {
    let rig = Rig::new(1);
    drop(copying(&rig));
    std::thread::sleep(Duration::from_secs(4));
    assert!(!rig.copied_data().join("just-written").exists());
    assert!(rig.hosts().is_empty());
}
