// SPDX-License-Identifier: GPL-3.0-or-later
//! Fields from one plugin to another (design
//! 2027-01-01, §3.3). The broker's own rules are tested with it
//! (`src/plugins/supply_tests.rs`); here is the engine around it, first
//! with a fake host, then with the real host and the `supply-probe`
//! plugin, installed twice: one asks, the other supplies.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::jobs::{JobState, JobView};
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{Engine, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);
const A: &str = "org.a";
const B: &str = "org.b";

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(300);
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn plug(id: &str) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: "1.0.0".into(),
        sha256: [1; 32],
        key: None,
        source: InstallSource::File,
        on: true,
        granted: vec![Permission::FieldsRead, Permission::RoutesRead],
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: 64 << 20,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

/// The data folder with `plugins` installed, each with a manifest that gives
/// it a name.
fn installed(plugins: &[(&str, &str)]) -> TempDir {
    installed_with(plugins, &[])
}

/// [`installed`], with the permission `without.1` never granted to
/// `without.0`.
fn installed_with(plugins: &[(&str, &str)], without: &[(&str, Permission)]) -> TempDir {
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let store = PluginStore::open(&data).unwrap();
    for (id, name) in plugins {
        let mut p = plug(id);
        p.granted
            .retain(|g| !without.iter().any(|(who, w)| who == id && w == g));
        store.upsert(&p).unwrap();
        let folder = data.join("plugins").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let manifest = format!(
            "id = \"{id}\"\nname = \"{name}\"\nversion = \"1.0.0\"\napi = \"0.2.0\"\n\
             author = \"A\"\nlicence = \"MIT\"\nsource = \"https://example.org/p\"\n\
             description = \"A test.\"\n[permissions]\n[files]\n\"plugin.wasm\" = \"{}\"\n",
            "00".repeat(32)
        );
        std::fs::write(folder.join("plugin.toml"), manifest).unwrap();
    }
    dir
}

// ---------------------------------------------------------------- fake host

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

struct Rig {
    _dir: TempDir,
    time: PluginTime,
    engine: Engine,
    host: FakeHost,
    next_req: Mutex<u64>,
}

fn offers(wants: Vec<EventKind>, menu: bool) -> Offers {
    Offers {
        layers: vec![],
        panels: vec![
            PanelInfo {
                id: "side".into(),
                title: "Side".into(),
                menu: false,
            },
            PanelInfo {
                id: "main".into(),
                title: "Main".into(),
                menu,
            },
        ],
        commands: vec![CommandInfo {
            name: "fetch".into(),
            title: "Fetch".into(),
            effect: EffectClass::Network,
            is_job: true,
            takes_position: false,
        }],
        settings_schema: None,
        wants,
    }
}

fn want() -> SupplyWant {
    SupplyWant {
        area: Bbox {
            south_deg: 1.0,
            west_deg: 2.0,
            north_deg: 3.0,
            east_deg: 4.0,
        },
        from_ms: 10,
        to_ms: 20,
        quantities: vec![FieldQuantity::WindMps],
    }
}

fn offer() -> SupplyOffer {
    SupplyOffer {
        title: "GFS".into(),
        about: "".into(),
        ends_ms: 30,
        size_bytes: 40,
        job: "fetch".into(),
        args: vec![],
    }
}

fn plugin_of(m: &ToHost) -> &str {
    match m {
        ToHost::Call { plugin, .. } => &plugin.0,
        _ => "",
    }
}

impl Rig {
    /// A asks, B (named "Weather") supplies. Both loaded, each with a button
    /// `go` on `main`.
    fn up() -> Rig {
        Rig::without(&[])
    }

    fn without(without: &[(&str, Permission)]) -> Rig {
        let dir = installed_with(&[(A, "Routing"), (B, "Weather")], without);
        let clock = FakeClock::new();
        let time = PluginTime::test();
        let (launcher, hosts) = FakeLauncher::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time.clone()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            ..Default::default()
        };
        let engine = common::open(cfg);
        let host = hosts.recv_timeout(WAIT).expect("a host was launched");
        for _ in 0..2 {
            let Some(ToHost::Load { plugin, .. }) =
                host.wait_for(WAIT, |m| matches!(m, ToHost::Load { .. }))
            else {
                panic!("no load")
            };
            let wants = if plugin.0 == B {
                vec![EventKind::SupplyAsked]
            } else {
                vec![]
            };
            host.send(&FromHost::Loaded {
                plugin,
                offers: offers(wants, true),
                compiled: None,
            });
        }
        let r = Rig {
            _dir: dir,
            time,
            engine,
            host,
            next_req: Mutex::new(1),
        };
        for id in [A, B] {
            wait_until("running", || r.state(id) == Some(PluginState::Running));
            let button = UiNode::new(
                "go",
                UiKind::Button {
                    label: "Go".into(),
                    style: ButtonStyle::Primary,
                },
                vec![],
            );
            let tree = UiNode::new("root", UiKind::Column, vec![button]);
            let set = Request::SetPanel {
                panel: "main".into(),
                tree,
            };
            assert_eq!(r.ask(id, set), Ok(Reply::Done));
        }
        r
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    fn send(&self, plugin: &str, request: Request) {
        let n = {
            let mut g = self.next_req.lock().unwrap();
            *g += 1;
            *g
        };
        self.host.send(&FromHost::Request {
            plugin: PluginId(plugin.into()),
            req: ReqId(n),
            request,
        });
    }

    fn ask(&self, plugin: &str, request: Request) -> Result<Reply, HostError> {
        self.send(plugin, request);
        let n = *self.next_req.lock().unwrap();
        let Some(ToHost::Reply { result, .. }) = self.host.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    /// The next call sent to this plugin.
    fn call(&self, plugin: &str) -> (CallId, Call) {
        let Some(ToHost::Call { id, call, .. }) = self.host.wait_for(WAIT, |m| {
            matches!(m, ToHost::Call { .. }) && plugin_of(m) == plugin
        }) else {
            panic!("no call for {plugin}")
        };
        (id, call)
    }

    fn done(&self, id: CallId) {
        self.host.send(&FromHost::CallDone {
            id,
            result: Ok(CallOutput::Done),
        });
    }

    /// The next supply event to this plugin, and the call done.
    fn event(&self, plugin: &str) -> SupplyEvent {
        let (id, call) = self.call(plugin);
        let Call::SupplyEvent(e) = call else {
            panic!("not a supply event: {call:?}")
        };
        self.done(id);
        e
    }

    fn press(&self, plugin: &str) -> CallId {
        self.engine
            .plugin_ui(plugin, "main", "go", UiAction::Press)
            .unwrap();
        let (id, call) = self.call(plugin);
        assert!(matches!(call, Call::Ui { .. }), "{call:?}");
        id
    }

    /// A asks and B answers: the ask and the offer's id.
    fn offered(&self) -> (u64, String) {
        let Ok(Reply::SupplyAsked { ask }) = self.ask(A, Request::SupplyAsk(want())) else {
            panic!("not asked")
        };
        assert_eq!(self.event(B), SupplyEvent::Asked { ask, want: want() });
        let answer = Request::SupplyAnswer {
            ask,
            offers: vec![offer()],
        };
        assert_eq!(self.ask(B, answer), Ok(Reply::Done));
        let SupplyEvent::Offers { offers, .. } = self.event(A) else {
            panic!("no offers")
        };
        (ask, offers[0].id.clone())
    }

    fn get(&self, ask: u64, offer: &str) -> Result<Reply, HostError> {
        let offer = offer.to_string();
        self.ask(A, Request::SupplyGet { ask, offer })
    }

    /// A press on A that gets the offer, and B's job call.
    fn got(&self, ask: u64, offer: &str) -> (CallId, u64) {
        let ui = self.press(A);
        assert_eq!(self.get(ask, offer), Ok(Reply::Done));
        self.done(ui);
        let (call, job) = self.call(B);
        let Call::Job { job, name, .. } = job else {
            panic!("no job: {job:?}")
        };
        assert_eq!(name, "fetch");
        (call, job)
    }

    fn jobs(&self) -> Vec<JobView> {
        self.engine.plugin_jobs()
    }

    fn settle(&self) {
        self.engine.plugins_barrier();
    }
}

#[test]
fn the_offers_name_the_supplier_and_say_if_the_network_is_metered() {
    let r = Rig::up();
    r.engine.set_metered(true);
    let Ok(Reply::SupplyAsked { ask }) = r.ask(A, Request::SupplyAsk(want())) else {
        panic!("not asked")
    };
    r.event(B);
    let answer = Request::SupplyAnswer {
        ask,
        offers: vec![offer()],
    };
    assert_eq!(r.ask(B, answer), Ok(Reply::Done));
    let SupplyEvent::Offers {
        metered, offers, ..
    } = r.event(A)
    else {
        panic!("no offers")
    };
    assert!(metered);
    assert_eq!(offers[0].supplier, "Weather");
}

#[test]
fn a_silent_supplier_is_waited_for_two_seconds() {
    let r = Rig::up();
    let Ok(Reply::SupplyAsked { ask }) = r.ask(A, Request::SupplyAsk(want())) else {
        panic!("not asked")
    };
    r.event(B);
    r.time.advance(Duration::from_millis(2000));
    assert_eq!(r.event(A), nothing(ask, 1));
}

fn nothing(ask: u64, unanswered: u32) -> SupplyEvent {
    SupplyEvent::Offers {
        ask,
        metered: false,
        unanswered,
        offers: vec![],
    }
}

impl Rig {
    fn asks(&self) -> u64 {
        let Ok(Reply::SupplyAsked { ask }) = self.ask(A, Request::SupplyAsk(want())) else {
            panic!("not asked")
        };
        ask
    }

    fn revoke(&self, id: &str, p: Permission) {
        self.engine.plugin_revoke(id, p, true).unwrap();
        self.settle();
    }

    /// No supply event comes to B.
    fn not_asked(&self) {
        assert_eq!(
            self.host.wait_for(Duration::from_millis(300), |m| matches!(
                m,
                ToHost::Call {
                    call: Call::SupplyEvent(SupplyEvent::Asked { .. }),
                    ..
                }
            )),
            None
        );
    }
}

// A plugin has no timer: an ask that comes too soon is taken and sent later.

fn asked(ask: u64) -> SupplyEvent {
    SupplyEvent::Asked { ask, want: want() }
}

#[test]
fn an_ask_within_a_second_is_taken_and_sent_when_the_second_is_over() {
    let r = Rig::up();
    let first = r.asks();
    assert_eq!(r.event(B), asked(first));
    let second = r.asks();
    let last = r.asks();
    assert!(first < second && second < last);
    r.not_asked();
    r.time.advance(Duration::from_millis(1000));
    // The last one only.
    assert_eq!(r.event(B), asked(last));
    // The two seconds count from now.
    r.time.advance(Duration::from_millis(1999));
    r.settle();
    r.time.advance(Duration::from_millis(1));
    assert_eq!(r.event(A), nothing(last, 1));
}

#[test]
fn suppliers_are_those_there_are_when_it_is_sent() {
    let r = Rig::up();
    r.asks();
    r.event(B);
    let held = r.asks();
    r.revoke(B, Permission::RoutesRead);
    r.time.advance(Duration::from_millis(1000));
    assert_eq!(r.event(A), nothing(held, 0));
    r.not_asked();
}

#[test]
fn an_ask_held_back_is_dropped_by_cancel_or_a_lost_permission() {
    let r = Rig::up();
    r.asks();
    r.event(B);
    let held = r.asks();
    let cancel = Request::SupplyCancel { ask: held };
    assert_eq!(r.ask(A, cancel), Ok(Reply::Done));
    r.time.advance(Duration::from_millis(1000));
    r.not_asked();

    let r = Rig::up();
    r.asks();
    r.event(B);
    r.asks();
    r.revoke(A, Permission::FieldsRead);
    r.time.advance(Duration::from_millis(1000));
    r.not_asked();
}

#[test]
fn a_plugin_that_loops_on_ask_is_held_by_the_limit_on_all_calls() {
    let r = Rig::up();
    // B is busy, so what it is asked waits for it.
    let busy = r.press(B);
    let mut taken = Vec::new();
    let refused = loop {
        match r.ask(A, Request::SupplyAsk(want())) {
            Ok(Reply::SupplyAsked { ask }) => taken.push(ask),
            other => break other,
        }
        assert!(taken.len() <= 100, "nothing holds it back");
    };
    assert_eq!(refused, Err(HostError::RateLimited));
    assert!(taken.len() >= 90, "{}", taken.len());
    // The first went at once, and was taken back unseen when it was replaced.
    // The others are held: only the last of them is ever sent.
    r.done(busy);
    r.not_asked();
    r.time.advance(Duration::from_millis(1000));
    assert_eq!(r.event(B), asked(*taken.last().unwrap()));
    r.not_asked();
}

// The area and times of a want can show where a person is going: only a
// plugin that may read routes is a supplier.

#[test]
fn a_supplier_without_routes_read_is_not_asked() {
    let r = Rig::without(&[(B, Permission::RoutesRead)]);
    assert_eq!(r.state(B), Some(PluginState::Running), "it still loads");
    let ask = r.asks();
    // At once: there is nobody to wait for.
    assert_eq!(r.event(A), nothing(ask, 0));
    r.not_asked();
    let answer = Request::SupplyAnswer {
        ask,
        offers: vec![offer()],
    };
    assert_eq!(r.ask(B, answer), Err(HostError::NotAllowed));
}

#[test]
fn a_permission_taken_away_before_the_asked_went_drops_it() {
    let r = Rig::up();
    // B is busy, so its asked waits.
    let busy = r.press(B);
    let ask = r.asks();
    r.revoke(B, Permission::RoutesRead);
    r.done(busy);
    assert_eq!(r.event(A), nothing(ask, 0));
    r.not_asked();
}

#[test]
fn a_permission_taken_away_before_it_answered_counts_as_none() {
    let r = Rig::up();
    let ask = r.asks();
    r.event(B);
    r.revoke(B, Permission::RoutesRead);
    // Nobody is waited for any more.
    assert_eq!(r.event(A), nothing(ask, 0));
    let answer = Request::SupplyAnswer {
        ask,
        offers: vec![offer()],
    };
    assert_eq!(r.ask(B, answer), Err(HostError::NotAllowed));
}

#[test]
fn a_permission_taken_away_from_a_silent_supplier_counts_as_none() {
    let r = Rig::up();
    let ask = r.asks();
    r.event(B);
    r.revoke(B, Permission::RoutesRead);
    r.time.advance(Duration::from_millis(2000));
    assert_eq!(r.event(A), nothing(ask, 0));
}

#[test]
fn a_permission_taken_away_after_the_offers_leaves_nothing_to_get() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    r.revoke(B, Permission::RoutesRead);
    let ui = r.press(A);
    assert!(matches!(r.get(ask, &offer), Err(HostError::Unavailable(_))));
    r.done(ui);
}

#[test]
fn get_is_only_for_a_press() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    assert_eq!(r.get(ask, &offer), Err(HostError::NotAllowed));
    r.settle();
    assert!(r.jobs().is_empty(), "no press, no download");
}

#[test]
fn get_starts_the_suppliers_job_as_its_own_press_would() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    let (call, job) = r.got(ask, &offer);
    r.settle();
    let [j] = r.jobs().try_into().unwrap();
    assert_eq!((j.plugin.as_str(), j.job), (B, job));
    assert_eq!(j.panel.as_deref(), Some("main"), "its panel in the menu");
    assert_eq!(j.state, JobState::Running);
    // A second get while it runs.
    let ui = r.press(A);
    assert_eq!(r.get(ask, &offer), Err(HostError::Busy));
    r.done(ui);
    let progress = Request::Progress {
        job,
        fraction: Some(0.5),
        text: "half\nway".into(),
    };
    assert_eq!(r.ask(B, progress), Ok(Reply::Done));
    assert_eq!(
        r.event(A),
        SupplyEvent::Progress {
            fraction: Some(0.5),
            text: "half way".into()
        }
    );
    r.done(call);
    assert_eq!(r.event(A), SupplyEvent::Done);
}

#[test]
fn a_supplier_with_a_job_is_busy() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    let ui = r.press(B);
    let start = Request::StartJob {
        name: "fetch".into(),
        args: vec![],
    };
    assert!(matches!(r.ask(B, start), Ok(Reply::JobStarted { .. })));
    let mine = r.press(A);
    assert_eq!(r.get(ask, &offer), Err(HostError::Busy));
    r.done(mine);
    r.done(ui);
}

#[test]
fn cancel_stops_the_job_this_ask_started_and_it_is_stopped() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    let (call, job) = r.got(ask, &offer);
    // The cancel goes to the host before the answer to the asker does.
    r.send(A, Request::SupplyCancel { ask });
    let cancel = r
        .host
        .wait_for(WAIT, |m| matches!(m, ToHost::Cancel { .. }));
    assert_eq!(
        cancel,
        Some(ToHost::Cancel {
            plugin: PluginId(B.into()),
            job
        })
    );
    r.done(call);
    assert_eq!(r.event(A), SupplyEvent::Stopped);
}

#[test]
fn the_chips_cancel_before_the_job_runs_is_stopped_too() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    // B is busy with a call, so the job waits.
    let busy = r.press(B);
    let ui = r.press(A);
    assert_eq!(r.get(ask, &offer), Ok(Reply::Done));
    r.done(ui);
    r.settle();
    let [j] = r.jobs().try_into().unwrap();
    assert_eq!(j.state, JobState::Waiting);
    r.engine.plugin_cancel_job(B, j.job);
    assert_eq!(r.event(A), SupplyEvent::Stopped);
    r.done(busy);
}

#[test]
fn a_supplier_switched_off_mid_job_is_failed() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    r.got(ask, &offer);
    r.engine.plugin_set_on(B, false).unwrap();
    assert_eq!(r.event(A), SupplyEvent::Failed("Stopped".into()));
    // And gone: not to be had again.
    let ui = r.press(A);
    assert!(matches!(r.get(ask, &offer), Err(HostError::Unavailable(_))));
    r.done(ui);
}

#[test]
fn a_supplier_that_crashes_or_is_removed_mid_job_is_failed() {
    let r = Rig::up();
    let (ask, offer) = r.offered();
    r.got(ask, &offer);
    r.host.send(&FromHost::Fault {
        plugin: PluginId(B.into()),
        kind: FaultKind::Trap,
        text: "boom".into(),
    });
    assert_eq!(r.event(A), SupplyEvent::Failed("Stopped".into()));

    let r = Rig::up();
    let (ask, offer) = r.offered();
    r.got(ask, &offer);
    r.engine.plugin_remove(B).unwrap();
    assert_eq!(r.event(A), SupplyEvent::Failed("Stopped".into()));
}

#[test]
fn without_fields_read_nothing_is_asked_or_told() {
    let r = Rig::up();
    assert_eq!(
        r.ask(B, Request::SupplyCancel { ask: 1 }),
        Err(HostError::InvalidInput("not this plugin's ask".into()))
    );
    let (ask, offer) = r.offered();
    let (call, _) = r.got(ask, &offer);
    r.engine
        .plugin_revoke(A, Permission::FieldsRead, true)
        .unwrap();
    r.settle();
    r.done(call);
    r.time.advance(Duration::from_secs(5));
    r.settle();
    assert_eq!(
        r.host.wait_for(Duration::from_millis(300), |m| matches!(
            m,
            ToHost::Call {
                call: Call::SupplyEvent(_),
                ..
            }
        )),
        None
    );
}

// ---------------------------------------------------------------- real guests

struct WasmCode(Vec<u8>);

impl PluginCode for WasmCode {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
}

struct Real {
    _dir: TempDir,
    engine: Engine,
    logs: Arc<Mutex<Vec<String>>>,
}

impl Real {
    /// The plugin `name` installed under each id, in the real host.
    fn new(name: &str, plugins: &[(&str, &str)]) -> Real {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/plugins/{name}.wasm"));
        let wasm = std::fs::read(&path).unwrap_or_else(|_| {
            panic!("build the test plugins first: scripts/build-plugins.sh ({path:?})")
        });
        let dir = installed(plugins);
        let mut cfg = common::config(dir.path(), &FakeClock::new());
        cfg.plugin_launcher = Some(Arc::new(dhruva_engine::plugins::InProcessLauncher::new()));
        cfg.plugin_hooks = PluginHooks {
            code: Some(Arc::new(WasmCode(wasm))),
            ..Default::default()
        };
        let engine = common::open(cfg);
        let logs = Arc::new(Mutex::new(Vec::new()));
        let sink = logs.clone();
        engine.plugin_set_log_sink(Arc::new(move |l: &str| {
            sink.lock().unwrap().push(l.to_string())
        }));
        Real {
            _dir: dir,
            engine,
            logs,
        }
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    /// The asker and the supplier, both running.
    fn pair() -> Real {
        let r = Real::new("supply-probe", &[(A, "Routing"), (B, "Weather")]);
        // The panel set in `init` is applied just after the plugin runs.
        for id in [A, B] {
            wait_until("running", || {
                r.state(id) == Some(PluginState::Running)
                    && r.engine.plugin_panel(id, "main").is_some()
            });
        }
        r
    }

    /// The first log line with `what`, once there is one.
    fn line(&self, what: &str) -> String {
        let find = || {
            self.logs
                .lock()
                .unwrap()
                .iter()
                .find(|l| l.contains(what))
                .cloned()
        };
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(l) = find() {
                return l;
            }
            assert!(
                Instant::now() < end,
                "no line with {what}: {:#?}",
                self.logs.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn count(&self, what: &str) -> usize {
        let logs = self.logs.lock().unwrap();
        logs.iter().filter(|l| l.contains(what)).count()
    }

    fn press(&self, node: &str) {
        self.engine
            .plugin_ui(A, "main", node, UiAction::Press)
            .unwrap();
    }
}

#[test]
fn one_real_plugin_gets_fields_from_another() {
    let r = Real::pair();
    r.engine.set_metered(true);
    r.press("ask");
    let asked = r.line("org.b: [Info] supply asked");
    // The want arrives whole, also across 180°.
    assert!(
        asked.contains("40 170 45 -170 1000000 90000000")
            && asked.contains("WindMps")
            && asked.contains("WaveHeightM"),
        "{asked}"
    );
    r.line("supply answered ok");
    let offers = r.line("org.a: [Info] supply offers");
    assert!(
        offers.contains("metered=true unanswered=0")
            && offers.contains("[Probe ok|Weather|100000000|100000]")
            && offers.contains("[Probe fail|Weather|"),
        "{offers}"
    );
    r.press("get-0");
    r.line("org.a: [Info] supply get-0 ok");
    r.line("supply progress Some(0.5) half");
    r.line("org.a: [Info] supply done");
    r.press("get-1");
    r.line("supply failed No data for that");
    r.press("get-2");
    r.line("supply get-2 ok");
    wait_until("the job runs", || {
        r.engine
            .plugin_jobs()
            .iter()
            .any(|j| j.plugin == B && j.state == JobState::Running)
    });
    r.press("cancel");
    r.line("org.a: [Info] supply stopped");
    assert!(r.engine.plugin_jobs().is_empty());
}

#[test]
fn a_real_asker_is_sent_its_offers_again_when_the_network_changes() {
    let r = Real::pair();
    r.press("ask");
    let first = r.line("org.a: [Info] supply offers 1 metered=false");
    // Nothing is asked again: the same offers come with the new flag.
    r.engine.set_metered(true);
    let again = r.line("org.a: [Info] supply offers 1 metered=true");
    assert_eq!(again, first.replace("metered=false", "metered=true"));
    r.engine.set_metered(false);
    wait_until("the third", || r.count(&first) == 2);
    assert_eq!(r.count("org.b: [Info] supply asked"), 1);
    // They are still the ones to get.
    r.press("get-0");
    r.line("org.a: [Info] supply get-0 ok");
}

#[test]
fn a_supplier_running_a_job_is_counted_as_unanswered() {
    let r = Real::pair();
    r.press("ask");
    r.line("supply offers 1 metered=false unanswered=0");
    r.press("get-2");
    wait_until("the job runs", || {
        r.engine
            .plugin_jobs()
            .iter()
            .any(|j| j.plugin == B && j.state == JobState::Running)
    });
    r.press("ask");
    let offers = r.line("supply offers 2 ");
    assert!(offers.ends_with("unanswered=1 "), "{offers}");
}

#[test]
fn a_plugin_that_wants_supply_asked_without_the_export_is_refused() {
    let r = Real::new("supply-no-export", &[(A, "Old")]);
    wait_until("refused", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let Some(PluginState::Stopped { reason }) = r.state(A) else {
        unreachable!()
    };
    assert!(
        reason.contains("supply-guest") && reason.contains("supply-asked"),
        "{reason}"
    );
}

#[test]
fn a_plugin_without_the_export_still_loads() {
    let r = Real::new("kit-probe", &[(A, "Old")]);
    wait_until("running", || r.state(A) == Some(PluginState::Running));
}
