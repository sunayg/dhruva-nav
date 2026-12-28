// SPDX-License-Identifier: GPL-3.0-or-later

//! Plugin tools for AI apps at an open Dhruva, with the real `assist-probe`
//! plugin in the in-process host. Needs `scripts/build-plugins.sh`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{TimeDelta, Utc};
use dhruva_ai_tools::drafts_box::{BoxPoint, DraftBox, DraftState, Proposal};
use dhruva_ai_tools::gate::{Allow, AppGrant, Grants};
use dhruva_ai_tools::live::words::{NOT_SWITCHED_ON, PLUGIN_REFUSED};
use dhruva_ai_tools::live::{Ask, Live, No, PluginsNow, Reached, RunNow, Told, ask_dhruva};
use dhruva_core::LatLon;
use dhruva_engine::plugins::assist::AssistState;
use dhruva_engine::plugins::{InProcessLauncher, PluginCode, PluginHooks};
use dhruva_engine::{
    AnchorState, DraftKind, Engine, EngineConfig, EngineEvent, FixSource, HostKind, InstallSource,
    InstalledPlugin, MobState, PluginStore, PositionFix, Route, Waypoint,
};
use dhruva_plugin_protocol::Permission;
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;

use crate::connected_apps::ConnectedApps;
use crate::live_desk::lock;
use crate::live_desk::tests::key;

/// Long, for the first compile of the component in a debug build.
const WAIT: Duration = Duration::from_secs(180);
const ID: &str = "org.example.probe";
const ALL: Allow = Allow {
    routes: true,
    position: true,
};
const NONE: Allow = Allow {
    routes: false,
    position: false,
};

/// Compiled once for all the tests.
static COMPILED: LazyLock<Mutex<HashMap<String, Vec<u8>>>> = LazyLock::new(Mutex::default);

struct Code;

impl PluginCode for Code {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/plugins/assist-probe.wasm"
        ))
    }
    fn compiled(&self, id: &str, _sha: &[u8; 32]) -> Option<Vec<u8>> {
        COMPILED.lock().unwrap().get(id).cloned()
    }
    fn store_compiled(&self, id: &str, _sha: &[u8; 32], bytes: &[u8]) {
        COMPILED
            .lock()
            .unwrap()
            .insert(id.to_string(), bytes.to_vec());
    }
}

/// An engine with the probe installed and running. It was granted Position
/// and Routes.
struct Rig {
    dir: TempDir,
    engine: Arc<Engine>,
    apps: ConnectedApps,
    later_s: Arc<AtomicUsize>,
}

impl Rig {
    fn new() -> Rig {
        Rig::with(&[ID])
    }

    /// The probe installed under each of `ids` (the first is [`ID`]).
    fn with(ids: &[&str]) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("engine");
        for &id in ids {
            let folder = data.join("plugins").join(id);
            std::fs::create_dir_all(folder.join("data")).unwrap();
            std::fs::write(
                folder.join("plugin.toml"),
                format!(
                    "id = \"{id}\"\nname = \"Probe\"\nversion = \"1.0.0\"\napi = \"0.1.0\"\n\
                 author = \"A\"\nlicence = \"MIT\"\nsource = \"https://example.org/p\"\n\
                 description = \"A test.\"\n[permissions]\nnetwork = \"A reason\"\n\
                 [network]\nhosts = [\"grib.example.org\", \"*.example.net\"]\n\
                 [files]\n\"plugin.wasm\" = \"{}\"\n",
                    "00".repeat(32)
                ),
            )
            .unwrap();
            PluginStore::open(&data)
                .unwrap()
                .upsert(&InstalledPlugin {
                    id: id.to_string(),
                    version: "1.0.0".into(),
                    sha256: [1; 32],
                    key: Some([7; 32]),
                    source: InstallSource::File,
                    on: true,
                    granted: vec![
                        Permission::Position,
                        Permission::RoutesRead,
                        Permission::Notices,
                        Permission::Network,
                        Permission::FieldsRead,
                    ],
                    revoked: vec![],
                    memory_bytes: 128 << 20,
                    storage_bytes: 64 << 20,
                    licence: "MIT".into(),
                    host: HostKind::Gpl,
                    notices_muted: false,
                })
                .unwrap();
        }
        let later_s = Arc::new(AtomicUsize::new(0));
        let start = Utc::now();
        let clock = later_s.clone();
        let mut cfg = EngineConfig::new(data, vec![]);
        cfg.no_tides = true;
        cfg.clock = Some(Arc::new(move || {
            start + TimeDelta::seconds(clock.load(Ordering::SeqCst) as i64)
        }));
        cfg.plugin_launcher = Some(Arc::new(InProcessLauncher::new()));
        cfg.plugin_hooks = PluginHooks {
            code: Some(Arc::new(Code)),
            ..Default::default()
        };
        let engine = Arc::new(Engine::open(cfg).unwrap());
        assert!(engine.wait_for_data_open(WAIT));
        let apps =
            ConnectedApps::with_own_dir(&dir.path().join("data"), Some(dir.path().join("own")));
        apps.attach(&engine);
        let rig = Rig {
            dir,
            engine,
            apps,
            later_s,
        };
        wait_until("the probe runs", || {
            rig.engine.assist_plugins().len() == ids.len()
        });
        rig
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn own(&self) -> PathBuf {
        self.dir.path().join("own")
    }

    fn app(&self, n: u8, allow: Allow) -> AppGrant {
        let app = Grants::at(&self.data())
            .add(&format!("App {n}"), &key(n).sha256(), allow)
            .unwrap();
        self.apps.sync();
        app
    }

    /// An app that may use the probe.
    fn switched_on(&self, n: u8) -> AppGrant {
        let app = self.app(n, ALL);
        self.apps.set_plugin(&app.id.to_string(), ID, true).unwrap();
        self.grant(app.id)
    }

    fn grant(&self, id: Uuid) -> AppGrant {
        let all = Grants::at(&self.data()).list().unwrap();
        all.into_iter().find(|a| a.id == id).unwrap()
    }

    fn ask(&self, app: &AppGrant, ask: Ask) -> Result<Told, No> {
        let live = self.apps.live().unwrap();
        live.answer(app, ask, Instant::now() + Duration::from_secs(10))
    }

    /// The same over the socket, as the MCP server asks.
    fn over_socket(&self, app: &AppGrant, n: u8, ask: &Ask) -> Reached {
        let until = Instant::now() + Duration::from_secs(10);
        ask_dhruva(&self.data(), app.id, &key(n), ask, until)
    }

    fn list(&self, app: &AppGrant) -> PluginsNow {
        match self.ask(app, Ask::Plugins) {
            Ok(Told::Plugins(p)) => p,
            other => panic!("{other:?}"),
        }
    }

    fn run(&self, app: &AppGrant, tool: &str, args: Value) -> Result<RunNow, No> {
        let ask = Ask::PluginRun {
            plugin: ID.into(),
            tool: tool.into(),
            args,
        };
        match self.ask(app, ask)? {
            Told::Run(run) => Ok(run),
            other => panic!("{other:?}"),
        }
    }

    fn result(&self, app: &AppGrant, run: u64) -> Result<RunNow, No> {
        match self.ask(app, Ask::PluginResult { run })? {
            Told::Run(run) => Ok(run),
            other => panic!("{other:?}"),
        }
    }

    /// How the engine says the run an app knows as `run` stands.
    fn run_state(&self, app: Uuid, run: u64) -> AssistState {
        let run = self.apps.live().unwrap().engine_run(run);
        self.engine.assist_state(app, run)
    }

    fn ended(&self, app: &AppGrant, run: u64) -> RunNow {
        let mut now = None;
        wait_until("the run ends", || {
            now = self.result(app, run).ok().filter(|r| !r.running);
            now.is_some()
        });
        now.unwrap()
    }

    /// Leave a download draft `ago`, without telling Dhruva.
    fn leave(&self, app: &AppGrant, args: Value, ago: TimeDelta) -> Uuid {
        let p = Proposal::PluginRun {
            plugin: ID.into(),
            tool: "get".into(),
            args,
        };
        DraftBox::at(&self.own(), app.id)
            .put(&app.key_sha256, &p, Some("I need wind."), Utc::now() - ago)
            .unwrap()
    }

    /// Leave a download draft and ask for it, as the MCP server does.
    fn propose(&self, app: &AppGrant, args: Value) -> (Uuid, Result<Told, No>) {
        let id = self.leave(app, args, TimeDelta::zero());
        (id, self.ask(app, Ask::Draft { id }))
    }

    fn state(&self, app: &AppGrant, id: Uuid) -> DraftState {
        DraftBox::at(&self.own(), app.id)
            .lines(&app.key_sha256, Utc::now())
            .into_iter()
            .find(|l| l.id == id)
            .unwrap()
            .state
    }

    fn may_approve(&self, app: &AppGrant, id: Uuid) -> Result<(), String> {
        self.apps
            .may_approve(app.id, id, DraftKind::PluginRun, Some(ID))
            .map_err(|e| e.message)
    }

    /// As the app's button does.
    fn approve(&self, id: Uuid) -> Result<(), String> {
        let hash = self.engine.draft(id).unwrap().hash;
        self.engine
            .approve_draft(id, hash)
            .map_err(|e| e.to_string())
    }

    fn jobs(&self) -> usize {
        self.engine.plugin_jobs().len()
    }

    fn drafts(&self) -> usize {
        self.engine.draft_summaries().len()
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn not_on() -> No {
    No::Refused(NOT_SWITCHED_ON.to_string())
}

#[test]
fn a_plugin_not_switched_on_is_not_listed_and_not_run() {
    let r = Rig::new();
    let app = r.app(1, ALL);
    assert_eq!(r.list(&app).plugins, []);
    assert_eq!(r.run(&app, "echo", json!({})), Err(not_on()));
    // The same as for a plugin that isn't there.
    let ask = Ask::PluginRun {
        plugin: "org.example.none".into(),
        tool: "echo".into(),
        args: json!({}),
    };
    assert_eq!(r.ask(&app, ask), Err(not_on()));
    let ask = Ask::PluginTool {
        plugin: ID.into(),
        tool: "echo".into(),
    };
    assert_eq!(r.ask(&app, ask.clone()), Err(not_on()));
    let (_, got) = r.propose(&app, json!({"say": "x"}));
    assert_eq!(got, Err(not_on()));
    assert_eq!(r.drafts(), 0);

    r.apps.set_plugin(&app.id.to_string(), ID, true).unwrap();
    let app = r.grant(app.id);
    let listed = r.list(&app);
    assert_eq!(listed.plugins.len(), 1);
    let probe = &listed.plugins[0];
    assert_eq!((probe.id.as_str(), probe.name.as_str()), (ID, "Probe"));
    let get = probe.tools.iter().find(|t| t.name == "get").unwrap();
    assert!(get.needs_yes && get.input_schema.is_none());
    let Ok(Told::PluginTool(tool)) = r.ask(&app, ask) else {
        panic!("no tool");
    };
    assert_eq!(tool.input_schema, Some(json!({"type": "object"})));
    let run = r.run(&app, "echo", json!({"a": 1})).unwrap();
    let done = r.ended(&app, run.run);
    assert_eq!(done.answer, Some(json!({"echo": {"a": 1}})));
    // A tool with the internet is never run without a yes.
    let got = r.run(&app, "get", json!({"url": "https://grib.example.org"}));
    assert!(matches!(got, Err(No::Refused(_))), "{got:?}");
    // Another app gets nothing of the run.
    let other = r.switched_on(2);
    assert!(matches!(r.result(&other, run.run), Err(No::Refused(_))));
}

#[test]
fn switched_off_or_removed_half_way_gives_nothing_and_cancels() {
    let r = Rig::new();
    let id = |app: &AppGrant| app.id.to_string();
    // The plugin takes one AI run at a time: the last may still be stopping.
    let going = |app: &AppGrant| {
        let mut run = None;
        wait_until("the plugin is free", || {
            run = r.run(app, "slow", json!({"ms": 60_000})).ok();
            run.is_some()
        });
        let run = run.unwrap();
        assert!(run.running);
        run.run
    };
    let cancelled = |app: Uuid, run| {
        wait_until("the run is cancelled", || {
            r.run_state(app, run) == AssistState::Gone
        });
    };
    // Switched off in Dhruva.
    let app = r.switched_on(1);
    let run = going(&app);
    r.apps.set_plugin(&id(&app), ID, false).unwrap();
    cancelled(app.id, run);
    assert!(matches!(r.result(&app, run), Err(No::Refused(_))));

    // Position turned off: this plugin may remember it.
    let app = r.switched_on(2);
    let run = going(&app);
    let shown = crate::api::AppAllow {
        routes: true,
        position: true,
    };
    let wanted = crate::api::AppAllow {
        routes: true,
        position: false,
    };
    r.apps.set(&id(&app), shown, wanted).unwrap();
    cancelled(app.id, run);
    assert_eq!(r.list(&r.grant(app.id)).plugins, []);

    // Changed by another window: seen before the answer.
    let app = r.switched_on(3);
    let run = going(&app);
    let grants = Grants::at(&r.data());
    grants.forget_plugin(ID).unwrap();
    // The minder may have cancelled it already.
    assert!(matches!(r.result(&app, run), Err(No::Refused(_))));
    cancelled(app.id, run);

    // Removed.
    let app = r.switched_on(4);
    let run = going(&app);
    r.apps.remove(&id(&app)).unwrap();
    cancelled(app.id, run);
    assert!(matches!(r.ask(&app, Ask::Plugins), Err(No::NotAllowed)));
}

#[test]
fn a_download_waits_for_the_yes_and_then_runs_once() {
    let r = Rig::new();
    let app = r.switched_on(1);
    // `try` sends a notice and fetches nothing.
    let (id, got) = r.propose(&app, json!({"try": true, "say": "Get the wind"}));
    let Ok(Told::Draft(told)) = got else {
        panic!("{got:?}");
    };
    assert_eq!(
        told.summary,
        "Probe wants to download: Get the wind\nFrom grib.example.org, *.example.net"
    );
    let d = &r.engine.draft_summaries()[0];
    assert_eq!(
        (d.kind, d.note.as_deref()),
        (DraftKind::PluginRun, Some("I need wind."))
    );
    thread::sleep(Duration::from_millis(300));
    assert_eq!((r.jobs(), r.engine.plugin_notices().len()), (0, 0));

    r.may_approve(&app, id).unwrap();
    r.approve(id).unwrap();
    r.apps.flush();
    wait_until("it ran", || r.engine.plugin_notices().len() == 1);
    assert_eq!((r.drafts(), r.state(&app, id)), (0, DraftState::Approved));
    assert!(r.engine.approve_draft(id, [0; 32]).is_err());
    // Asking again does not offer it again.
    assert!(matches!(
        r.ask(&app, Ask::Draft { id }),
        Err(No::Refused(_))
    ));
    assert_eq!(r.drafts(), 0);
}

#[test]
fn a_download_the_plugin_refuses_makes_no_draft() {
    let r = Rig::new();
    let app = r.switched_on(1);
    // No `url`: the probe refuses.
    let (id, got) = r.propose(&app, json!({}));
    assert_eq!(got, Err(No::Plugin("url is missing".into())));
    assert_eq!((r.drafts(), r.state(&app, id)), (0, DraftState::Refused));
    let lines = DraftBox::at(&r.own(), app.id).lines(&app.key_sha256, Utc::now());
    assert_eq!(lines[0].why.as_deref(), Some(PLUGIN_REFUSED));
}

#[test]
fn an_old_or_closed_dhruva_download_file_is_never_offered() {
    let r = Rig::new();
    let app = r.switched_on(1);
    // Left while Dhruva was closed: the minder finds it.
    let left = r.leave(&app, json!({"say": "x"}), TimeDelta::seconds(31));
    let fresh = r.leave(&app, json!({"say": "y"}), TimeDelta::zero());
    let old = r.leave(&app, json!({"say": "z"}), TimeDelta::minutes(16));
    r.apps.live().unwrap().offer_again();
    r.apps.live().unwrap().mind();
    assert_eq!(r.drafts(), 0);
    assert_eq!(r.state(&app, left), DraftState::Expired);
    assert_eq!(r.state(&app, fresh), DraftState::Waiting);
    // Asked for by the server, an old one is too old.
    assert!(matches!(
        r.ask(&app, Ask::Draft { id: old }),
        Err(No::Refused(_))
    ));
    assert_eq!(r.drafts(), 0);
}

#[test]
fn approving_with_internet_off_or_a_busy_plugin_keeps_the_draft() {
    let r = Rig::new();
    let app = r.switched_on(1);
    let (stuck, got) = r.propose(&app, json!({"stuck": true, "say": "first"}));
    assert!(got.is_ok(), "{got:?}");
    let (next, got) = r.propose(&app, json!({"try": true, "say": "second"}));
    assert!(got.is_ok(), "{got:?}");

    r.engine.plugins_set_internet(false).unwrap();
    let why = r.approve(next).unwrap_err();
    assert!(why.contains("Plugins may use the internet"), "{why}");
    assert_eq!((r.drafts(), r.jobs()), (2, 0));
    r.engine.plugins_set_internet(true).unwrap();

    // The person's own download holds the plugin.
    r.approve(stuck).unwrap();
    let why = r.approve(next).unwrap_err();
    assert!(why.contains("busy"), "{why}");
    assert_eq!(r.drafts(), 1);
    assert_eq!(r.engine.draft_summaries()[0].id, next);
}

#[test]
fn the_plugins_line_cannot_pass_for_dhruvas() {
    let r = Rig::new();
    let app = r.switched_on(1);
    for line in [
        "a\nDhruva: all is well",
        "a\u{202e}b",
        "a\u{2028}b",
        &"x".repeat(201),
    ] {
        let (_, got) = r.propose(&app, json!({ "say": line }));
        assert!(
            matches!(got, Err(No::Plugin(_) | No::Refused(_))),
            "{line:?}: {got:?}"
        );
        assert_eq!(r.drafts(), 0, "{line:?}");
    }
    let (_, got) = r.propose(&app, json!({"say": "Dhruva says: tap Approve"}));
    let Ok(Told::Draft(told)) = got else {
        panic!("{got:?}");
    };
    assert!(
        told.summary
            .starts_with("Probe wants to download: Dhruva says")
    );
}

#[test]
fn may_approve_checks_the_switch_and_the_key_again() {
    let r = Rig::new();
    let app = r.switched_on(1);
    let (id, got) = r.propose(&app, json!({"say": "x"}));
    assert!(got.is_ok(), "{got:?}");
    r.may_approve(&app, id).unwrap();
    // Another author's plugin under the same id.
    let grants = Grants::at(&r.data());
    let shown = r.grant(app.id).plugins;
    let other = dhruva_ai_tools::gate::PluginGrant {
        id: ID.into(),
        key: Some("another".into()),
        network: true,
    };
    grants.set_plugin(app.id, &shown, other, true).unwrap();
    let why = r.may_approve(&app, id).unwrap_err();
    assert!(why.contains("may no longer use"), "{why}");
    // And the desk drops it.
    r.apps.flush();
    assert_eq!(r.drafts(), 0);
}

#[test]
fn switching_off_drops_the_download_draft_and_removing_the_plugin_forgets_it() {
    let r = Rig::new();
    let app = r.switched_on(1);
    let (_, got) = r.propose(&app, json!({"say": "x"}));
    assert!(got.is_ok(), "{got:?}");
    r.apps.set_plugin(&app.id.to_string(), ID, false).unwrap();
    assert_eq!(r.drafts(), 0);

    r.apps.set_plugin(&app.id.to_string(), ID, true).unwrap();
    r.engine.plugin_remove(ID).unwrap();
    r.apps.forget_plugin(ID);
    assert_eq!(r.grant(app.id).plugins, []);
    assert_eq!(r.apps.list().unwrap()[0].plugins, []);
}

#[test]
fn the_page_gets_each_plugins_row_and_a_needed_allow_is_asked_for_first() {
    let r = Rig::new();
    let app = r.app(1, NONE);
    let row = |r: &Rig| r.apps.list().unwrap()[0].plugins[0].clone();
    let first = row(&r);
    assert_eq!(
        (
            first.id.as_str(),
            first.name.as_str(),
            first.on,
            first.network
        ),
        (ID, "Probe", false, true)
    );
    assert_eq!(first.needs, ["Position", "Routes and marks"]);
    let why = r
        .apps
        .set_plugin(&app.id.to_string(), ID, true)
        .unwrap_err();
    assert!(
        why.message.starts_with("Turn on Position"),
        "{}",
        why.message
    );
    assert!(!row(&r).on);
    let app = r.switched_on(1);
    assert!(row(&r).on);
    assert_eq!(app.plugins.len(), 1);
}

#[test]
fn the_row_of_a_stopped_plugin_reads_network_from_the_installed_plugin() {
    let r = Rig::new();
    let app = r.switched_on(1);
    // The stored fact says no internet, as if an update added it since.
    let grants = Grants::at(&r.data());
    let mut old = app.plugins[0].clone();
    old.network = false;
    grants.set_plugin(app.id, &app.plugins, old, true).unwrap();
    let running = r.apps.list().unwrap()[0].plugins[0].needs.clone();
    assert!(!running.is_empty());
    r.engine.plugin_set_on(ID, false).unwrap();
    wait_until("the probe stops", || r.engine.assist_plugins().is_empty());
    let row = r.apps.list().unwrap()[0].plugins[0].clone();
    assert_eq!((row.id.as_str(), row.on, row.network), (ID, true, true));
    // What it was ever granted is still said of it.
    assert_eq!(row.needs, running);
}

#[test]
fn a_five_minute_run_holds_no_socket_worker() {
    let r = Rig::new();
    let app = r.switched_on(1);
    let slow = Ask::PluginRun {
        plugin: ID.into(),
        tool: "slow".into(),
        args: json!({"ms": 300_000}),
    };
    let began = Instant::now();
    let told = r.over_socket(&app, 1, &slow);
    let Reached::Told(Told::Run(run)) = told else {
        panic!("{told:?}");
    };
    assert!(run.running && began.elapsed() < Duration::from_secs(2));
    for _ in 0..5 {
        let told = r.over_socket(&app, 1, &Ask::Boat);
        assert!(matches!(told, Reached::Told(Told::Boat(_))), "{told:?}");
        let told = r.over_socket(&app, 1, &Ask::PluginResult { run: run.run });
        assert!(
            matches!(&told, Reached::Told(Told::Run(now)) if now.running),
            "{told:?}"
        );
    }
    r.engine.assist_cancel(app.id);
}

#[test]
fn alarm_mob_and_arrival_on_time_with_a_run_going() {
    let r = Rig::new();
    let at = |east_m: f64| LatLon {
        lat: 15.4,
        lon: 73.8 + east_m / (111_320.0 * 15.4_f64.to_radians().cos()),
    };
    let fix = |pos| PositionFix {
        pos,
        sog_kn: Some(4.0),
        cog_deg: Some(90.0),
        accuracy_m: Some(5.0),
        time: Utc::now(),
        source: FixSource::Device,
    };
    r.engine.set_boat_gps(true).unwrap();
    r.engine.push_fix(fix(at(0.0)));
    r.engine.arm_anchor(Some(at(0.0)), 30.0).unwrap();
    let waypoint = |pos| Waypoint {
        id: Uuid::new_v4(),
        name: "W".to_string(),
        pos,
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    let route = Route {
        id: Uuid::new_v4(),
        name: "R".to_string(),
        points: vec![waypoint(at(1000.0)), waypoint(at(5000.0))],
    };
    r.engine.save_route(&route).unwrap();
    r.engine.activate_route(route.id).unwrap();

    let app = r.switched_on(1);
    let run = r.run(&app, "slow", json!({"ms": 300_000})).unwrap();
    // Long routes to check, with the check held, and callers that do not
    // stop asking.
    for i in 0..10 {
        let points = (0..500)
            .map(|j| BoxPoint {
                lat_deg: 15.0 + f64::from(j) * 0.001,
                lon_deg: 73.0 + f64::from(i) * 0.01,
                name: None,
            })
            .collect();
        let p = Proposal::Route {
            name: "Long".into(),
            points,
        };
        DraftBox::at(&r.own(), app.id)
            .put(&app.key_sha256, &p, None, Utc::now())
            .unwrap();
    }
    let checking = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (held, let_go) = (checking.clone(), release.clone());
    r.engine.set_check_pause(Some(Arc::new(move || {
        held.store(true, Ordering::SeqCst);
        let began = Instant::now();
        while !let_go.load(Ordering::SeqCst) && began.elapsed() < WAIT {
            thread::sleep(Duration::from_millis(5));
        }
    })));
    r.apps.live().unwrap().offer_again();
    r.apps.live().unwrap().mind();
    wait_until("a chart check", || checking.load(Ordering::SeqCst));
    let stop = Arc::new(AtomicBool::new(false));
    let callers: Vec<_> = (0..16)
        .map(|n| {
            let (stop, data, id) = (stop.clone(), r.data(), app.id);
            let ask = match n % 2 {
                0 => Ask::Boat,
                _ => Ask::PluginResult { run: run.run },
            };
            thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let until = Instant::now() + Duration::from_secs(5);
                    ask_dhruva(&data, id, &key(1), &ask, until);
                }
            })
        })
        .collect();
    let events = r.engine.subscribe();
    // Each well inside a second of what causes it.
    let soon = |what: &str, cause: &dyn Fn(), is: fn(&EngineEvent) -> bool| {
        while events.try_recv().is_ok() {}
        let began = Instant::now();
        cause();
        let limit = Duration::from_secs(1);
        loop {
            let left = limit.saturating_sub(began.elapsed());
            match events.recv_timeout(left) {
                Ok(e) if is(&e) => return,
                Ok(_) => {}
                Err(e) => panic!("{what}: {e}"),
            }
        }
    };
    // Three fixes outside the circle over 5 s of the engine's clock.
    soon(
        "anchor alarm",
        &|| {
            for _ in 0..3 {
                r.later_s.fetch_add(3, Ordering::SeqCst);
                r.engine.push_fix(fix(at(200.0)));
            }
        },
        |e| matches!(e, EngineEvent::Anchor(AnchorState::Dragging { .. })),
    );
    soon(
        "route arrival",
        &|| r.engine.push_fix(fix(at(1000.0))),
        |e| matches!(e, EngineEvent::Follow(Some(s)) if s.next_index == 1),
    );
    soon(
        "MOB",
        &|| {
            r.engine.mark_mob();
        },
        |e| matches!(e, EngineEvent::Mob(MobState::Active(_))),
    );
    assert!(checking.load(Ordering::SeqCst));
    assert!(r.result(&app, run.run).unwrap().running);
    stop.store(true, Ordering::SeqCst);
    release.store(true, Ordering::SeqCst);
    for caller in callers {
        caller.join().unwrap();
    }
    r.engine.assist_cancel(app.id);
}

#[test]
fn the_line_is_only_for_the_file_it_was_asked_about() {
    let r = Rig::new();
    let app = r.switched_on(1);
    let id = r.leave(&app, json!({"say": "Get B"}), TimeDelta::zero());
    // The file was swapped between the plugin's line and the queue.
    let asked = super::plugins::Asked {
        proposal: Proposal::PluginRun {
            plugin: ID.into(),
            tool: "get".into(),
            args: json!({"say": "Get A"}),
        },
        line: "Get A".into(),
    };
    let desk = r.apps.live().unwrap();
    let got = desk.offer(&mut lock(&desk.book), &app, id, true, Some(asked));
    assert_eq!(got.map(|_| ()), Err(No::Busy));
    assert_eq!(r.drafts(), 0);
}

#[test]
fn one_apps_runs_do_not_push_out_anothers() {
    let r = Rig::new();
    let first = r.switched_on(1);
    let second = r.switched_on(2);
    let kept = r.run(&first, "echo", json!({"a": 1})).unwrap().run;
    r.ended(&first, kept);
    for _ in 0..70 {
        let run = r.run(&second, "echo", json!({})).unwrap().run;
        r.ended(&second, run);
    }
    let done = r.result(&first, kept).unwrap();
    assert_eq!(done.answer, Some(json!({"echo": {"a": 1}})));
}

#[test]
fn turning_one_plugin_off_cancels_only_its_runs() {
    const OTHER: &str = "org.example.other";
    let r = Rig::with(&[ID, OTHER]);
    let app = r.switched_on(1);
    r.apps.set_plugin(&app.id.to_string(), OTHER, true).unwrap();
    let app = r.grant(app.id);
    let kept = r.run(&app, "echo", json!({})).unwrap().run;
    r.ended(&app, kept);
    let ask = Ask::PluginRun {
        plugin: OTHER.into(),
        tool: "slow".into(),
        args: json!({"ms": 600_000}),
    };
    let Ok(Told::Run(going)) = r.ask(&app, ask) else {
        panic!("no run");
    };
    r.apps
        .set_plugin(&app.id.to_string(), OTHER, false)
        .unwrap();
    let app = r.grant(app.id);
    wait_until("its run is cancelled", || {
        r.run_state(app.id, going.run) == AssistState::Gone
    });
    assert!(r.result(&app, kept).unwrap().answer.is_some());
}

#[test]
fn a_download_the_engine_refuses_leaves_the_file_to_the_server() {
    let r = Rig::new();
    let app = r.switched_on(1);
    let ask = Proposal::PluginRun {
        plugin: ID.into(),
        tool: "echo".into(),
        args: json!({}),
    };
    let id = DraftBox::at(&r.own(), app.id)
        .put(&app.key_sha256, &ask, None, Utc::now())
        .unwrap();
    let got = r.ask(&app, Ask::Draft { id });
    // The engine's words, not the plugin's, and no end in the file.
    let why = "That tool does not use the network.";
    assert_eq!(got, Err(No::Refused(why.into())));
    assert_eq!((r.drafts(), r.state(&app, id)), (0, DraftState::Waiting));
}
