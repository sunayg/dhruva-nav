// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs of a plugin's tool for an AI app (AI part 4): the real `assist-probe`
//! plugin in the in-process host. Needs `scripts/build-plugins.sh`. The
//! plugin clock is moved by hand; the network is a local HTTPS server.

mod common;
#[path = "support/net_server.rs"]
mod net_server;

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::timing::core_takes;
use common::{FakeClock, fix_at};
use dhruva_core::LatLon;
use dhruva_engine::plugins::assist::{AssistRefused, AssistState};
use dhruva_engine::plugins::jobs::{JobState, JobView};
use dhruva_engine::plugins::net::{NetTest, Resolver};
use dhruva_engine::plugins::{
    ExitReason, HostConn, HostLauncher, HostMemory, InProcessLauncher, PluginCode, PluginHooks,
    PluginState, PluginTime,
};
use dhruva_engine::{
    AiDraft, AiDraftData, AnchorState, Engine, HostKind, InstallSource, InstalledPlugin,
    PluginStore,
};
use dhruva_plugin_protocol::{Permission, UiAction, UiKind, UiNode};
use net_server::{Server, respond};
use tempfile::TempDir;
use uuid::Uuid;

/// Long, for the first compile of the component in a debug build.
const WAIT: Duration = Duration::from_secs(180);
const ID: &str = "org.example.probe";
const HOST: &str = "tiles.example.org";
const SECOND: &str = "org.example.second";
const APP: Uuid = Uuid::from_u128(1);
const OTHER: Uuid = Uuid::from_u128(2);
const PERSON: &str = "A person is using this plugin. Ask again later.";

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wasm() -> Vec<u8> {
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/plugins/assist-probe.wasm"
    ));
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Run scripts/build-plugins.sh first.",
            path.display()
        )
    })
}

/// The component, with the compiled code kept so a reload is quick.
struct Code {
    wasm: Vec<u8>,
    compiled: Mutex<HashMap<String, Vec<u8>>>,
}

impl PluginCode for Code {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        Ok(self.wasm.clone())
    }
    fn compiled(&self, id: &str, _sha: &[u8; 32]) -> Option<Vec<u8>> {
        self.compiled.lock().unwrap().get(id).cloned()
    }
    fn store_compiled(&self, id: &str, _sha: &[u8; 32], bytes: &[u8]) {
        self.compiled
            .lock()
            .unwrap()
            .insert(id.to_string(), bytes.to_vec());
    }
}

struct Loopback;

impl Resolver for Loopback {
    fn resolve(&self, _host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        Ok(vec!["127.0.0.1".parse().unwrap()])
    }
}

const PERMS: [Permission; 7] = [
    Permission::Position,
    Permission::RoutesRead,
    Permission::Notices,
    Permission::Propose,
    Permission::Files,
    Permission::Network,
    Permission::FieldsRead,
];

/// The in-process host, with the memory it says it uses set by a test.
struct Launcher {
    inner: InProcessLauncher,
    memory: Mutex<Option<HostMemory>>,
    kills: AtomicUsize,
}

impl HostLauncher for Launcher {
    fn launch(&self, kind: HostKind) -> std::io::Result<HostConn> {
        self.inner.launch(kind)
    }
    fn kill(&self, kind: HostKind) {
        self.kills.fetch_add(1, Ordering::SeqCst);
        self.inner.kill(kind)
    }
    fn exit_reason(&self, kind: HostKind) -> ExitReason {
        self.inner.exit_reason(kind)
    }
    fn memory(&self, _kind: HostKind) -> Option<HostMemory> {
        self.memory.lock().unwrap().clone()
    }
}

struct Rig {
    dir: TempDir,
    clock: FakeClock,
    time: PluginTime,
    launcher: Arc<Launcher>,
    server: Server,
    /// Lets the server answer a request for `/hold`.
    release: Sender<()>,
    /// The plugin's log.
    logs: Arc<Mutex<Vec<String>>>,
    engine: Engine,
}

impl Rig {
    fn new() -> Rig {
        Rig::with(&[ID], None)
    }

    /// The probe installed under each of `ids` (the first is [`ID`]), and
    /// hosts with `workers` threads.
    fn with(ids: &[&str], workers: Option<usize>) -> Rig {
        Rig::build(ids, workers, &PERMS)
    }

    /// As [`Rig::with`], with these permissions granted.
    fn build(ids: &[&str], workers: Option<usize>, perms: &[Permission]) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        for &id in ids {
            let folder = data.join("plugins").join(id);
            std::fs::create_dir_all(folder.join("data")).unwrap();
            std::fs::write(folder.join("data/forecast-a"), "100000").unwrap();
            std::fs::write(
                folder.join("plugin.toml"),
                format!(
                    "id = \"{id}\"\nname = \"Probe\"\nversion = \"1.0.0\"\napi = \"0.1.0\"\n\
                 author = \"A\"\nlicence = \"MIT\"\nsource = \"https://example.org/p\"\n\
                 description = \"A test.\"\n[permissions]\nnetwork = \"A reason\"\n\
                 [network]\nhosts = [\"{HOST}\"]\n[files]\n\"plugin.wasm\" = \"{}\"\n",
                    "00".repeat(32)
                ),
            )
            .unwrap();
            {
                let store = PluginStore::open(&data).unwrap();
                store
                    .upsert(&InstalledPlugin {
                        id: id.to_string(),
                        version: "1.0.0".into(),
                        sha256: [1; 32],
                        key: Some([7; 32]),
                        source: InstallSource::File,
                        on: true,
                        granted: perms.to_vec(),
                        revoked: vec![],
                        memory_bytes: 128 << 20,
                        storage_bytes: 64 << 20,
                        licence: "MIT".into(),
                        host: HostKind::Gpl,
                        notices_muted: false,
                    })
                    .unwrap();
            }
        }
        let (release, held) = channel::<()>();
        let held = Mutex::new(held);
        let server = Server::https(
            &[HOST],
            Arc::new(move |req, w| {
                if req.path == "/hold" {
                    let _ = held.lock().unwrap().recv();
                }
                respond(w, 200, &[], b"101325")
            }),
        );
        let clock = FakeClock::new();
        let time = PluginTime::test();
        let launcher = Arc::new(Launcher {
            inner: match workers {
                Some(n) => InProcessLauncher::with_workers(n),
                None => InProcessLauncher::new(),
            },
            memory: Mutex::new(None),
            kills: AtomicUsize::new(0),
        });
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(launcher.clone());
        cfg.plugin_hooks = PluginHooks {
            workers,
            time: Some(time.clone()),
            code: Some(Arc::new(Code {
                wasm: wasm(),
                compiled: Mutex::default(),
            })),
            net: Some(NetTest {
                resolver: Some(Arc::new(Loopback)),
                allow: vec!["127.0.0.1".parse().unwrap()],
                roots: vec![server.cert_der.clone()],
                any_port: true,
                interfaces: Some(vec![]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let engine = common::open(cfg);
        let logs = Arc::new(Mutex::new(Vec::new()));
        let sink = logs.clone();
        engine.plugin_set_log_sink(Arc::new(move |l: &str| {
            sink.lock().unwrap().push(l.to_string())
        }));
        let rig = Rig {
            dir,
            clock,
            time,
            launcher,
            server,
            release,
            logs,
            engine,
        };
        rig.wait_up();
        rig
    }

    fn state(&self) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == ID)
            .map(|(_, s)| s)
    }

    /// Running, with its tools known.
    fn wait_up(&self) {
        wait_until("the probe runs", || {
            self.state() == Some(PluginState::Running) && !self.engine.assist_plugins().is_empty()
        });
        self.engine.plugins_barrier();
    }

    fn start(&self, tool: &str, args: &str) -> u64 {
        // An event call (a fix, a colour change) never makes this busy.
        self.engine
            .assist_start(APP, ID, tool, args)
            .unwrap_or_else(|e| panic!("{tool}: {e:?}"))
    }

    /// Starts `stubborn` and waits until the plugin is in its loop: before
    /// that a cancel only takes the job off the host's queue.
    fn stubborn(&self) -> u64 {
        let count = || {
            let logs = self.logs.lock().unwrap();
            logs.iter().filter(|l| l.contains("stubborn runs")).count()
        };
        let before = count();
        let run = self.start("stubborn", "{}");
        wait_until("it loops", || count() > before);
        run
    }

    fn state_of(&self, run: u64) -> AssistState {
        self.engine.assist_state(APP, run)
    }

    fn end(&self, run: u64) -> AssistState {
        wait_until("the run ends", || {
            !matches!(self.state_of(run), AssistState::Running { .. })
        });
        self.state_of(run)
    }

    fn done(&self, tool: &str, args: &str) -> serde_json::Value {
        let run = self.start(tool, args);
        match self.end(run) {
            AssistState::Done(v) => v,
            other => panic!("{tool}: {other:?}"),
        }
    }

    fn failed(&self, run: u64) -> String {
        match self.end(run) {
            AssistState::Failed(why) => why,
            other => panic!("{other:?}"),
        }
    }

    /// Move the plugin clock without the heartbeat judging the jump.
    fn jump(&self, secs: u64) {
        self.engine.set_foreground(false);
        self.engine.plugins_barrier();
        self.time.advance(Duration::from_secs(secs));
        self.engine.set_foreground(true);
        self.engine.plugins_barrier();
    }

    fn press(&self, node: &str) {
        self.engine
            .plugin_ui(ID, "main", node, UiAction::Press)
            .unwrap();
    }

    fn line(&self) -> String {
        fn find(n: &UiNode) -> Option<String> {
            match &n.kind {
                UiKind::Text { text, .. } => Some(text.clone()),
                _ => n.children.iter().find_map(find),
            }
        }
        self.engine
            .plugin_panel(ID, "main")
            .and_then(|n| find(&n))
            .unwrap_or_default()
    }

    fn jobs(&self) -> Vec<JobView> {
        self.engine.plugin_jobs()
    }

    fn strikes(&self) -> usize {
        PluginStore::open(&self.dir.path().join("data"))
            .unwrap()
            .strikes(ID)
            .len()
    }

    fn files(&self) -> Vec<(String, String)> {
        let mut v: Vec<_> =
            std::fs::read_dir(self.dir.path().join("data/plugins").join(ID).join("data"))
                .unwrap()
                .map(|e| {
                    let e = e.unwrap();
                    (
                        e.file_name().to_string_lossy().into_owned(),
                        std::fs::read_to_string(e.path()).unwrap(),
                    )
                })
                .collect();
        v.sort();
        v
    }

    /// Everything a run may not change.
    fn what_is_there(&self) -> String {
        format!(
            "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
            self.engine.plugin_panel(ID, "main"),
            self.engine.plugin_layers(),
            self.files(),
            self.engine.plugin_fields().unwrap().list_with_generation(),
            self.engine.drafts(),
            self.engine.plugin_notices(),
            self.jobs(),
        )
    }

    fn url(&self) -> String {
        format!(r#"{{"url":"https://{HOST}:{}/w"}}"#, self.server.port())
    }
}

#[test]
fn running_plugins_and_their_tools_are_listed() {
    let r = Rig::new();
    let list = r.engine.assist_plugins();
    assert_eq!(list.len(), 1);
    let p = &list[0];
    assert_eq!((p.id.as_str(), p.name.as_str()), (ID, "Probe"));
    assert!(p.needs_position && p.needs_routes && !p.blocked);
    // SHA-256 of 32 bytes of 7, not the key itself.
    let key = p.key.as_deref().unwrap();
    assert_eq!(key.len(), 64);
    assert_ne!(key, "07".repeat(32));
    let names: Vec<_> = p.tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["echo", "slow", "stubborn", "touch", "field", "get"]);
}

#[test]
fn a_run_reads_and_answers() {
    let r = Rig::new();
    assert_eq!(r.done("echo", r#"{"x":1}"#)["echo"]["x"], 1);
    assert_eq!(r.done("field", "{}")["value"], 100000.0);
    // The same answered at once, for a question that waits.
    let got = r
        .engine
        .assist_ask(ID, "get", &r.url(), Instant::now() + WAIT);
    assert!(got.unwrap().starts_with("Get a forecast from https://"));
    let none = r.engine.assist_ask(ID, "echo", "{}", Instant::now() + WAIT);
    assert!(matches!(none, Err(AssistRefused::Bad(_))), "{none:?}");
    let f = r.engine.forecasts_on_hand();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].source, "assist-probe");
}

#[test]
fn a_run_changes_nothing() {
    let r = Rig::new();
    let before = r.what_is_there();
    let got = r.done("touch", "{}");
    let got = got.as_object().unwrap();
    assert!(got.len() >= 18, "{got:?}");
    for (what, answer) in got {
        assert_eq!(answer, "NotAllowed", "{what}");
    }
    r.engine.plugins_barrier();
    assert_eq!(r.what_is_there(), before);
    assert!(r.server.requests().is_empty());
}

#[test]
fn no_command_of_a_plugin_can_be_run() {
    let r = Rig::new();
    for command in ["work", "wipe"] {
        assert_eq!(
            r.engine.assist_start(APP, ID, command, "{}"),
            Err(AssistRefused::NoSuchTool)
        );
        assert_eq!(
            r.engine
                .assist_ask(ID, command, "{}", Instant::now() + WAIT),
            Err(AssistRefused::NoSuchTool)
        );
        assert_eq!(
            r.engine.assist_approved(ID, command, "{}"),
            Err(AssistRefused::NoSuchTool)
        );
    }
    assert_eq!(
        r.engine.assist_start(APP, "org.example.none", "echo", "{}"),
        Err(AssistRefused::NoSuchTool)
    );
}

#[test]
fn a_question_that_is_no_object_or_too_large_is_refused() {
    let r = Rig::new();
    let large = format!(r#"{{"a":"{}"}}"#, "a".repeat(8 * 1024));
    for args in ["[]", "x", &large] {
        let got = r.engine.assist_start(APP, ID, "echo", args);
        assert!(matches!(got, Err(AssistRefused::Bad(_))), "{got:?}");
    }
}

#[test]
fn a_network_tool_needs_a_yes() {
    let r = Rig::new();
    assert_eq!(
        r.engine.assist_start(APP, ID, "get", &r.url()),
        Err(AssistRefused::NeedsYes)
    );
    r.engine.plugins_barrier();
    assert!(r.server.requests().is_empty());
}

#[test]
fn an_approved_run_downloads_and_shows_its_chip() {
    let r = Rig::new();
    r.engine.plugins_set_internet(false).unwrap();
    assert_eq!(
        r.engine.assist_approved(ID, "get", &r.url()),
        Err(AssistRefused::InternetOff)
    );
    assert!(r.jobs().is_empty());
    r.engine.plugins_set_internet(true).unwrap();
    r.engine.assist_approved(ID, "get", &r.url()).unwrap();
    assert_eq!(r.jobs().len(), 1, "the chip");
    wait_until("the job is done", || {
        r.jobs().first().is_some_and(|j| j.state == JobState::Done)
    });
    // The plugin's answer is not kept, not even in the chip.
    assert_eq!(r.jobs()[0].text, "Done");
    assert_eq!(r.server.requests().len(), 1);
    assert!(
        r.files()
            .contains(&("forecast-got".into(), "101325".into()))
    );
    assert_eq!(r.engine.forecasts_on_hand().len(), 1);
    assert_eq!(r.engine.plugin_fields().unwrap().field_count(), 2);
}

#[test]
fn an_approved_run_may_not_propose_or_pick_a_file() {
    let r = Rig::new();
    let events = r.engine.subscribe();
    r.engine
        .assist_approved(ID, "get", r#"{"try":true}"#)
        .unwrap();
    wait_until("the job is done", || {
        r.jobs().first().is_some_and(|j| j.state == JobState::Done)
    });
    assert!(r.engine.drafts().is_empty());
    assert_eq!(r.engine.plugin_notices().len(), 1, "a notice is allowed");
    let asked = events.try_iter().any(|e| {
        matches!(
            e,
            dhruva_engine::EngineEvent::Plugins(
                dhruva_engine::plugins::PluginEvent::PickFile { .. }
            )
        )
    });
    assert!(!asked);
}

#[test]
fn a_press_cancels_the_run_and_starts_in_6_seconds() {
    let r = Rig::new();
    r.press("work");
    wait_until("the person's own job", || {
        r.jobs().first().is_some_and(|j| j.state == JobState::Done)
    });
    let last = r.jobs();
    let run = r.start("slow", r#"{"ms":60000}"#);
    r.engine.plugins_barrier();
    let pressed = Instant::now();
    r.press("go");
    wait_until("the press is handled", || r.line() == "pressed");
    assert!(pressed.elapsed() < Duration::from_secs(6));
    assert_eq!(r.failed(run), PERSON);
    assert_eq!(r.jobs(), last);
    assert_eq!(r.strikes(), 0);
}

#[test]
fn a_press_is_not_lost_when_the_run_ignores_the_cancel() {
    let r = Rig::new();
    let run = r.stubborn();
    r.press("work");
    assert_eq!(r.failed(run), PERSON);
    wait_until("the person's job after the reload", || {
        r.jobs().first().is_some_and(|j| j.state == JobState::Done)
    });
    assert_eq!(r.strikes(), 0);
}

#[test]
fn a_run_over_its_time_ends() {
    let r = Rig::new();
    let run = r.start("slow", r#"{"ms":600000}"#);
    r.jump(299);
    assert!(matches!(r.state_of(run), AssistState::Running { .. }));
    r.jump(2);
    assert_eq!(
        r.failed(run),
        "The run took over 5 minutes and was stopped."
    );
    assert_eq!(r.state(), Some(PluginState::Running));
}

#[test]
fn two_broken_runs_block_ai_and_leave_no_strike() {
    let r = Rig::new();
    for _ in 0..2 {
        r.wait_up();
        let run = r.stubborn();
        r.jump(301);
        r.failed(run);
    }
    r.wait_up();
    assert_eq!(r.strikes(), 0);
    assert!(r.engine.assist_plugins()[0].blocked);
    assert_eq!(
        r.engine.assist_start(APP, ID, "echo", "{}"),
        Err(AssistRefused::Blocked)
    );
    assert_eq!(
        r.engine.assist_approved(ID, "get", &r.url()),
        Err(AssistRefused::Blocked)
    );
    r.press("go");
    wait_until("a press works", || r.line() == "pressed");
}

#[test]
fn the_host_dying_in_a_run_strikes_nobody() {
    let r = Rig::new();
    for _ in 0..2 {
        r.wait_up();
        let run = r.start("slow", r#"{"ms":600000}"#);
        r.engine.plugins_barrier();
        r.launcher.kill(HostKind::Gpl);
        r.failed(run);
        r.engine.plugins_barrier();
        // Past the back-off before the host is started again.
        r.jump(10);
    }
    r.wait_up();
    assert_eq!(r.strikes(), 0);
    assert_eq!(
        r.engine.assist_start(APP, ID, "echo", "{}"),
        Err(AssistRefused::Blocked)
    );
}

#[test]
fn one_run_at_a_time_and_results_go_after_10_minutes() {
    let r = Rig::new();
    let slow = r.start("slow", r#"{"ms":600000}"#);
    assert_eq!(
        r.engine.assist_start(OTHER, ID, "echo", "{}"),
        Err(AssistRefused::Busy)
    );
    assert_eq!(
        r.engine
            .assist_ask(ID, "get", &r.url(), Instant::now() + WAIT),
        Err(AssistRefused::Busy)
    );
    r.engine.assist_cancel(APP);
    assert_eq!(r.state_of(slow), AssistState::Gone);
    let next = Mutex::new(None);
    wait_until("the cancelled run lets go", || {
        let got = r.engine.assist_start(APP, ID, "echo", "{}").ok();
        *next.lock().unwrap() = got;
        got.is_some()
    });
    let run = next.into_inner().unwrap().unwrap();
    assert!(matches!(r.end(run), AssistState::Done(_)));
    r.jump(599);
    assert!(matches!(r.state_of(run), AssistState::Done(_)));
    r.jump(1);
    assert_eq!(r.state_of(run), AssistState::Gone);
}

#[test]
fn a_running_job_of_the_person_makes_a_run_busy() {
    let r = Rig::new();
    // The yes made it the person's own job; the server holds its answer.
    let url = format!(r#"{{"url":"https://{HOST}:{}/hold"}}"#, r.server.port());
    r.engine.assist_approved(ID, "get", &url).unwrap();
    wait_until("the request is at the server", || {
        !r.server.requests().is_empty()
    });
    assert_eq!(
        r.engine.assist_start(APP, ID, "echo", "{}"),
        Err(AssistRefused::Busy)
    );
    r.release.send(()).unwrap();
    wait_until("the job is done", || r.jobs()[0].state == JobState::Done);
    r.done("echo", "{}");
}

#[test]
fn a_yes_is_the_persons_job_and_stops_another_apps_run() {
    let r = Rig::new();
    for stubborn in [false, true] {
        let asked = r.server.requests().len();
        let run = if stubborn {
            r.stubborn()
        } else {
            r.start("slow", r#"{"ms":600000}"#)
        };
        let from = Instant::now();
        // Another app's run goes: the yes is taken all the same.
        r.engine.assist_approved(ID, "get", &r.url()).unwrap();
        // Busy now with the person's own job.
        assert_eq!(
            r.engine.assist_approved(ID, "get", &r.url()),
            Err(AssistRefused::Busy)
        );
        assert_eq!(r.failed(run), PERSON);
        wait_until("the approved job is done", || {
            r.jobs().first().is_some_and(|j| j.state == JobState::Done)
        });
        assert!(from.elapsed() < Duration::from_secs(20));
        assert_eq!(r.server.requests().len(), asked + 1);
        r.wait_up();
    }
    assert_eq!(r.strikes(), 0);
}

#[test]
fn a_press_that_waits_is_not_lost_when_the_host_dies_in_a_run() {
    let r = Rig::new();
    r.stubborn();
    r.press("go");
    r.engine.plugins_barrier();
    r.launcher.kill(HostKind::Gpl);
    wait_until("the host is gone", || {
        r.state() != Some(PluginState::Running)
    });
    // Past the back-off before the host is started again.
    r.jump(10);
    wait_until("the press runs in the new host", || r.line() == "pressed");
    assert_eq!(r.strikes(), 0);
}

#[test]
fn saved_tracks_need_position_in_a_run() {
    let tracks =
        |perms: &[Permission]| Rig::build(&[ID], None, perms).done("echo", r#"{"tracks":true}"#);
    let had = tracks(&PERMS);
    assert_eq!(had["list"], "ok", "{had}");
    assert_ne!(had["read"], "NotAllowed", "{had}");
    let routes_only: Vec<_> = PERMS
        .into_iter()
        .filter(|p| *p != Permission::Position)
        .collect();
    let got = tracks(&routes_only);
    assert_eq!(
        got,
        serde_json::json!({ "list": "NotAllowed", "read": "NotAllowed" })
    );
}

#[test]
fn another_apps_run_is_gone() {
    let r = Rig::new();
    let run = r.start("echo", "{}");
    r.end(run);
    assert_eq!(r.engine.assist_state(OTHER, run), AssistState::Gone);
    r.engine.assist_cancel(OTHER);
    assert!(matches!(r.state_of(run), AssistState::Done(_)));
    assert_eq!(r.state_of(run + 100), AssistState::Gone);
}

#[test]
fn an_answer_that_is_no_json_object_fails() {
    let r = Rig::new();
    for args in [
        r#"{"raw":"[1]"}"#,
        r#"{"raw":"no json"}"#,
        r#"{"bytes":49153}"#,
    ] {
        let run = r.start("echo", args);
        r.failed(run);
    }
    assert_eq!(
        r.done("echo", r#"{"bytes":49152}"#)["a"]
            .as_str()
            .map(str::len),
        Some(49144)
    );
    assert_eq!(r.strikes(), 0);
}

#[test]
fn runs_take_no_core() {
    let r = Rig::new();
    let (run, takes) = core_takes(|| r.start("slow", r#"{"ms":600000}"#));
    assert_eq!(takes, 0, "start");
    let (_, takes) = core_takes(|| {
        r.state_of(run);
        r.engine.assist_plugins();
        r.engine.forecasts_on_hand();
        r.engine.assist_cancel(APP);
    });
    assert_eq!(takes, 0, "state, lists and cancel");
    r.engine.plugins_barrier();
    wait_until("the plugin is free", || {
        let (got, takes) = core_takes(|| {
            let until = Instant::now() + WAIT;
            r.engine.assist_ask(ID, "get", &r.url(), until)
        });
        assert_eq!(takes, 0, "ask");
        got.is_ok()
    });
    let (got, takes) = core_takes(|| r.engine.assist_approved(ID, "get", &r.url()));
    assert_eq!((got, takes), (Ok(()), 0), "approved");
}

#[test]
fn the_anchor_alarm_and_mob_do_not_wait_for_a_run_that_never_ends() {
    let r = Rig::new();
    let at = LatLon {
        lat: 50.0,
        lon: -1.0,
    };
    r.engine.set_boat_gps(true).unwrap();
    r.engine.push_fix(fix_at(at, &r.clock));
    r.engine.arm_anchor(None, 50.0).unwrap();
    let run = r.stubborn();
    let from = Instant::now();
    for _ in 0..3 {
        r.clock.advance(3);
        let out = LatLon {
            lat: 50.01,
            lon: -1.0,
        };
        r.engine.push_fix(fix_at(out, &r.clock));
    }
    assert!(
        matches!(r.engine.anchor_state(), AnchorState::Dragging { .. }),
        "{:?}",
        r.engine.anchor_state()
    );
    r.engine.mark_mob();
    assert!(from.elapsed() < Duration::from_secs(1));
    assert!(matches!(r.state_of(run), AssistState::Running { .. }));
    r.engine.assist_cancel(APP);
}

const TOO_LONG: &str = "The run took over 5 minutes and was stopped.";

#[test]
fn a_persons_job_cancels_the_run_that_holds_the_job_slot() {
    // Two workers: one may run a job.
    let r = Rig::with(&[ID, SECOND], Some(2));
    wait_until("both run", || r.engine.assist_plugins().len() == 2);
    let run = r.start("slow", r#"{"ms":600000}"#);
    r.engine.plugins_barrier();
    let pressed = Instant::now();
    r.engine
        .plugin_ui(SECOND, "main", "work", UiAction::Press)
        .unwrap();
    wait_until("the person's job is done", || {
        r.jobs().first().is_some_and(|j| j.state == JobState::Done)
    });
    assert!(pressed.elapsed() < Duration::from_secs(6));
    assert_eq!(r.failed(run), PERSON);
    // Runs and jobs are numbered by one counter.
    assert_ne!(r.jobs()[0].job, run);
    assert_eq!(r.strikes(), 0);
}

#[test]
fn a_press_in_a_run_that_ignores_the_cancel_keeps_the_last_result() {
    let r = Rig::new();
    r.press("work");
    wait_until("the person's own job", || {
        r.jobs().first().is_some_and(|j| j.state == JobState::Done)
    });
    let last = r.jobs();
    let run = r.stubborn();
    r.press("go");
    assert_eq!(r.failed(run), PERSON);
    wait_until("the press runs after the reload", || r.line() == "pressed");
    assert_eq!(r.jobs(), last);
    assert_eq!(r.strikes(), 0);
}

#[test]
fn an_approved_run_over_its_time_is_stopped() {
    let r = Rig::new();
    let url = format!(r#"{{"url":"https://{HOST}:{}/hold"}}"#, r.server.port());
    r.engine.assist_approved(ID, "get", &url).unwrap();
    wait_until("the request is at the server", || {
        !r.server.requests().is_empty()
    });
    r.jump(299);
    assert_eq!(r.jobs()[0].state, JobState::Running);
    r.jump(2);
    r.release.send(()).unwrap();
    wait_until("the chip says why", || {
        r.jobs()
            .first()
            .is_some_and(|j| j.state == JobState::Failed)
    });
    assert_eq!(r.jobs()[0].text, TOO_LONG);
    assert_eq!(r.strikes(), 0);
    assert_eq!(r.state(), Some(PluginState::Running));
}

#[test]
fn an_approved_run_that_ignores_the_stop_or_crashes_leaves_no_strike() {
    let r = Rig::new();
    r.engine
        .assist_approved(ID, "get", r#"{"stuck":true}"#)
        .unwrap();
    r.engine.plugins_barrier();
    r.jump(301);
    wait_until("the chip says why", || {
        r.jobs().first().is_some_and(|j| j.text == TOO_LONG)
    });
    r.wait_up();
    assert_eq!(r.strikes(), 0);
    r.engine
        .assist_approved(ID, "get", r#"{"crash":true}"#)
        .unwrap();
    wait_until("it broke", || {
        r.jobs()
            .first()
            .is_some_and(|j| j.state == JobState::Failed)
    });
    r.wait_up();
    assert_eq!(r.strikes(), 0);
}

#[test]
fn a_line_a_person_could_misread_is_refused() {
    let r = Rig::new();
    let ask = |say: String| {
        let args = serde_json::json!({ "say": say }).to_string();
        r.engine.assist_ask(ID, "get", &args, Instant::now() + WAIT)
    };
    assert_eq!(ask("a".repeat(200)), Ok("a".repeat(200)));
    for say in [
        "a".repeat(201),
        "a\nb".into(),
        "a\u{202e}b".into(),
        String::new(),
        "  ".into(),
    ] {
        r.engine.plugins_barrier();
        // The host refuses it first, the engine if the host does not.
        assert!(
            matches!(
                ask(say.clone()),
                Err(AssistRefused::Bad(_) | AssistRefused::Plugin(_))
            ),
            "{say:?}"
        );
    }
}

#[test]
fn a_permission_the_plugin_no_longer_asks_for_is_still_listed() {
    let r = Rig::new();
    let store = PluginStore::open(&r.dir.path().join("data")).unwrap();
    let mut row = store.get(ID).unwrap().unwrap();
    // As after an update that asks for neither.
    row.granted
        .retain(|p| !matches!(p, Permission::Position | Permission::RoutesRead));
    store.upsert(&row).unwrap();
    let p = &r.engine.assist_plugins()[0];
    assert!(p.needs_position && p.needs_routes);
}

/// Three workers, two of them taken by the person's approved runs that never
/// end: an AI's run is held back.
fn rig_with_busy_workers() -> Rig {
    const THIRD: &str = "org.example.third";
    let r = Rig::with(&[ID, SECOND, THIRD], Some(3));
    wait_until("all run", || r.engine.assist_plugins().len() == 3);
    for id in [SECOND, THIRD] {
        r.engine
            .assist_approved(id, "get", r#"{"stuck":true}"#)
            .unwrap();
    }
    r.engine.plugins_barrier();
    r
}

#[test]
fn a_quick_tool_held_back_gives_up_after_10_seconds() {
    let r = rig_with_busy_workers();
    let run = r.start("echo", "{}");
    r.jump(9);
    assert!(matches!(r.state_of(run), AssistState::Running { .. }));
    r.jump(2);
    assert_eq!(r.failed(run), "Dhruva is busy. Ask again later.");
    assert_eq!(r.strikes(), 0);
}

#[test]
fn a_job_that_never_started_does_not_say_it_ran_too_long() {
    let r = rig_with_busy_workers();
    let run = r.start("slow", r#"{"ms":10}"#);
    // A quick tool's 10 s are not a job's.
    r.jump(11);
    assert!(matches!(r.state_of(run), AssistState::Running { .. }));
    r.jump(290);
    assert_eq!(r.failed(run), "Dhruva is busy. Ask again later.");
}

#[test]
fn a_host_over_memory_while_an_ai_runs_elsewhere_strikes_nobody() {
    let r = Rig::with(&[ID, SECOND], None);
    wait_until("both run", || r.engine.assist_plugins().len() == 2);
    let run = r.start("slow", r#"{"ms":600000}"#);
    r.engine.plugins_barrier();
    *r.launcher.memory.lock().unwrap() = Some(HostMemory {
        total_bytes: 2 << 30,
        per_plugin: vec![(SECOND.to_string(), 1500 << 20), (ID.to_string(), 1 << 20)],
    });
    r.time.advance(Duration::from_secs(5));
    wait_until("the host is killed", || {
        r.launcher.kills.load(Ordering::SeqCst) == 1
    });
    *r.launcher.memory.lock().unwrap() = None;
    r.failed(run);
    r.engine.plugins_barrier();
    let store = PluginStore::open(&r.dir.path().join("data")).unwrap();
    assert!(
        store.strikes(SECOND).is_empty(),
        "{:?}",
        store.strikes(SECOND)
    );
    assert!(store.strikes(ID).is_empty());
}

#[test]
fn a_press_ends_a_waiting_question_and_it_is_not_the_plugins_no() {
    const THIRD: &str = "org.example.third";
    // Three workers: with two taken by the person's downloads, no question
    // of an AI's is sent to the last.
    let r = Rig::with(&[ID, SECOND, THIRD], Some(3));
    wait_until("all run", || r.engine.assist_plugins().len() == 3);
    let url = format!(r#"{{"url":"https://{HOST}:{}/hold"}}"#, r.server.port());
    for id in [SECOND, THIRD] {
        r.engine.assist_approved(id, "get", &url).unwrap();
    }
    wait_until("both downloads wait", || r.server.requests().len() == 2);
    let engine = &r.engine;
    let got = std::thread::scope(|scope| {
        let url = r.url();
        let asked = scope.spawn(move || engine.assist_ask(ID, "get", &url, Instant::now() + WAIT));
        std::thread::sleep(Duration::from_millis(500));
        engine.plugins_barrier();
        assert!(!asked.is_finished(), "the question was not kept waiting");
        r.press("go");
        asked.join().unwrap()
    });
    assert_eq!(got, Err(AssistRefused::Person));
    for _ in 0..2 {
        r.release.send(()).unwrap();
    }
}

#[test]
fn a_changed_plugin_ends_its_download_draft() {
    let r = Rig::new();
    let data = r.dir.path().join("data");
    let waiting = || {
        let d = r
            .engine
            .add_ai_draft(&AiDraft {
                id: Uuid::new_v4(),
                app: APP,
                app_name: "Test app".into(),
                made: r.clock.now(),
                what: AiDraftData::PluginRun {
                    plugin: ID.into(),
                    tool: "get".into(),
                    args: r.url(),
                    asks: "Get it".into(),
                },
                note: None,
            })
            .unwrap();
        r.engine.draft(d.id).unwrap()
    };
    let d = waiting();
    let store = PluginStore::open(&data).unwrap();
    let mut row = store.get(ID).unwrap().unwrap();
    // As an update that names the same sites does.
    row.sha256 = [2; 32];
    store.upsert(&row).unwrap();
    let why = r
        .engine
        .approve_draft(d.id, d.hash)
        .unwrap_err()
        .to_string();
    assert!(why.contains("The plugin has changed"), "{why}");
    assert!(r.engine.draft(d.id).is_none());
    assert!(r.server.requests().is_empty());
    // The new one may be proposed, and runs.
    let d = waiting();
    r.engine.approve_draft(d.id, d.hash).unwrap();
}
