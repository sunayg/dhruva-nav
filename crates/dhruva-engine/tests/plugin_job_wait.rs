// SPDX-License-Identifier: GPL-3.0-or-later
//! A job that answers presses while it waits (weather flow design §4.2):
//! `next-press` and `start-fetch`. A fake host plays the plugin host; the
//! server is the broker tests' local HTTPS one.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/net_server.rs"]
mod net_server;
#[path = "support/pkg.rs"]
mod pkg;

use std::net::IpAddr;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::net::{NetTest, Resolver};
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{Engine, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use net_server::{Handler, Server, respond};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(20);
const A: &str = "org.example.a";
const HOST: &str = "tiles.example.org";
const NET: &[Permission] = &[Permission::Network];

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::yield_now();
    }
}

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

/// Every name is the test server.
struct Local;

impl Resolver for Local {
    fn resolve(&self, _host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        Ok(vec!["127.0.0.1".parse().unwrap()])
    }
}

struct Spec {
    id: &'static str,
    perms: &'static [Permission],
    hosts: Vec<&'static str>,
    storage_bytes: u64,
}

fn spec(id: &'static str) -> Spec {
    Spec {
        id,
        perms: NET,
        hosts: vec![HOST],
        storage_bytes: 64 << 20,
    }
}

fn installed(s: &Spec) -> InstalledPlugin {
    InstalledPlugin {
        id: s.id.to_string(),
        version: "1.0.0".into(),
        sha256: [1; 32],
        key: None,
        source: InstallSource::File,
        on: true,
        granted: s.perms.to_vec(),
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: s.storage_bytes,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

fn manifest(s: &Spec) -> String {
    let q = |v: &[&str]| {
        v.iter()
            .map(|h| format!("\"{h}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut m = format!(
        "id = \"{}\"\nname = \"Net test {}\"\nversion = \"1.0.0\"\napi = \"0.2.0\"\nauthor = \"A\"\n\
         licence = \"MIT\"\nsource = \"https://example.org/p\"\ndescription = \"A test.\"\n[permissions]\n",
        s.id, s.id
    );
    for p in s.perms {
        let n = match p {
            Permission::Network => "network",
            Permission::Files => "files",
            _ => continue,
        };
        m.push_str(&format!("{n} = \"A reason\"\n"));
    }
    if s.perms.contains(&Permission::Network) {
        m.push_str(&format!("[network]\nhosts = [{}]\n", q(&s.hosts)));
    }
    m.push_str("[files]\n\"plugin.wasm\" = \"");
    m.push_str(&"00".repeat(32));
    m.push_str("\"\n");
    m
}

fn offers(panels: &[&str]) -> Offers {
    Offers {
        layers: vec![],
        panels: panels
            .iter()
            .map(|p| PanelInfo {
                id: p.to_string(),
                title: p.to_string(),
                menu: true,
            })
            .collect(),
        commands: vec![CommandInfo {
            name: "get".into(),
            title: "Get".into(),
            effect: EffectClass::Computes,
            is_job: true,
            takes_position: false,
        }],
        settings_schema: None,
        wants: vec![],
    }
}

struct Rig {
    dir: TempDir,
    hosts: Receiver<FakeHost>,
    engine: Engine,
    next_req: Mutex<u64>,
}

impl Rig {
    fn new(specs: &[Spec], cert: &[u8], allow_loopback: bool) -> Rig {
        Rig::build(specs, cert, allow_loopback, |_| {})
    }

    /// Like `new`, with a change to the broker's test settings.
    fn build(
        specs: &[Spec],
        cert: &[u8],
        allow_loopback: bool,
        tweak: impl FnOnce(&mut NetTest),
    ) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        {
            let store = PluginStore::open(&data).unwrap();
            for s in specs {
                store.upsert(&installed(s)).unwrap();
                let folder = data.join("plugins").join(s.id);
                std::fs::create_dir_all(&folder).unwrap();
                std::fs::write(folder.join("plugin.toml"), manifest(s)).unwrap();
            }
        }
        let clock = FakeClock::new();
        let (launcher, hosts) = FakeLauncher::new();
        let mut net = NetTest {
            resolver: Some(Arc::new(Local)),
            allow: if allow_loopback {
                vec!["127.0.0.1".parse().unwrap()]
            } else {
                vec![]
            },
            roots: if cert.is_empty() {
                vec![]
            } else {
                vec![cert.to_vec()]
            },
            // The test server's port is random, and the machine's own
            // addresses (127.0.0.1 among them) are not the point here.
            any_port: true,
            interfaces: Some(vec![]),
            ..Default::default()
        };
        tweak(&mut net);
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(PluginTime::test()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            net: Some(net),
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            dir,
            hosts,
            engine,
            next_req: Mutex::new(1),
        }
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    fn up(&self, ids: &[&str], panels: &[&str]) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) =
                h.wait_for(WAIT, |m| matches!(m, ToHost::Load { .. }))
            else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers(panels),
                compiled: None,
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.state(id) == Some(PluginState::Running)
            });
        }
        h
    }

    fn req_id(&self) -> u64 {
        let mut g = self.next_req.lock().unwrap();
        *g += 1;
        *g
    }

    /// Send a request without waiting for the answer.
    fn send(&self, h: &FakeHost, plugin: &str, request: Request) -> u64 {
        let n = self.req_id();
        h.send(&FromHost::Request {
            plugin: PluginId(plugin.into()),
            req: ReqId(n),
            request,
        });
        n
    }

    fn answer(&self, h: &FakeHost, n: u64) -> Result<Reply, HostError> {
        let Some(ToHost::Reply { result, .. }) = h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
        let n = self.send(h, plugin, request);
        self.answer(h, n)
    }

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self.dir.path().join("data"))
            .unwrap()
            .strikes(id)
            .len()
    }
}

fn get(url: &str) -> FetchRequest {
    FetchRequest {
        method: HttpMethod::Get,
        url: url.into(),
        headers: vec![],
        body: vec![],
        to_file: None,
    }
}

/// A server that holds every answer until told. The second value lets one
/// request through; the third says a request arrived.
fn holding() -> (Server, std::sync::mpsc::Sender<()>, Receiver<()>) {
    let (go_tx, go_rx) = channel::<()>();
    let (came_tx, came_rx) = channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let came_tx = Mutex::new(came_tx);
    let h: Handler = Arc::new(move |_, w| {
        let _ = came_tx.lock().unwrap().send(());
        let _ = go_rx.lock().unwrap().recv_timeout(WAIT);
        respond(w, 200, &[], b"late");
    });
    (Server::https(&[HOST], h), go_tx, came_rx)
}

fn url(s: &Server) -> String {
    format!("https://{HOST}:{}/f", s.port())
}

fn button(id: &str) -> UiNode {
    UiNode::new(
        id,
        UiKind::Button {
            label: "Go".into(),
            style: ButtonStyle::Normal,
        },
        vec![],
    )
}

/// The panels `main` and `other`; `main` with two buttons.
fn set_main(r: &Rig, h: &FakeHost, second: UiNode) {
    let tree = UiNode::new("root", UiKind::Column, vec![button("go"), second]);
    let set = Request::SetPanel {
        panel: "main".into(),
        tree,
    };
    assert_eq!(r.ask(h, A, set), Ok(Reply::Done));
}

fn rig(cert: &[u8]) -> (Rig, FakeHost) {
    let r = Rig::new(&[spec(A)], cert, true);
    let h = r.up(&[A], &["main", "other"]);
    set_main(&r, &h, button("two"));
    (r, h)
}

/// Starts job 7; returns its call.
fn start_job(r: &Rig, h: &FakeHost) -> CallId {
    r.engine.plugin_test_start_job(A, 7, "get");
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Job { .. },
                ..
            }
        )
    }) else {
        panic!("no job call")
    };
    id
}

fn press(r: &Rig, node: &str) {
    r.engine
        .plugin_ui(A, "main", node, UiAction::Press)
        .unwrap();
}

fn next_press(r: &Rig, h: &FakeHost) -> Option<String> {
    match r.ask(h, A, Request::NextPress { job: 7 }) {
        Ok(Reply::Press(p)) => p.map(|p| {
            assert_eq!(p.panel, "main");
            p.node
        }),
        other => panic!("{other:?}"),
    }
}

fn done(h: &FakeHost, id: CallId) {
    h.send(&FromHost::CallDone {
        id,
        result: Ok(CallOutput::Done),
    });
}

/// The node of the next `on-ui` call.
fn ui_call(h: &FakeHost) -> (CallId, String) {
    let Some(ToHost::Call {
        id,
        call: Call::Ui { node, .. },
        ..
    }) = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Ui { .. },
                ..
            }
        )
    })
    else {
        panic!("no ui call")
    };
    (id, node)
}

#[test]
fn a_press_during_a_hanging_fetch_is_answered_within_a_second() {
    let (s, go, came) = holding();
    let (r, h) = rig(&s.cert_der);
    start_job(&r, &h);
    let fetch = r.send(&h, A, Request::StartFetch(get(&url(&s))));
    came.recv_timeout(WAIT).expect("the fetch started");
    assert_eq!(next_press(&r, &h), None);
    let pressed = Instant::now();
    press(&r, "two");
    wait_until("the press", || next_press(&r, &h).as_deref() == Some("two"));
    assert!(pressed.elapsed() < Duration::from_secs(1));
    assert_eq!(next_press(&r, &h), None, "once");
    go.send(()).unwrap();
    let Ok(Reply::Fetched { body, .. }) = r.answer(&h, fetch) else {
        panic!("not fetched")
    };
    assert_eq!(body, b"late");
}

#[test]
fn open_panel_works_from_a_press_in_wait_and_not_after_the_next_wait() {
    let (r, h) = rig(&[]);
    start_job(&r, &h);
    let open = || Request::OpenPanel("other".into());
    assert_eq!(r.ask(&h, A, open()), Err(HostError::NotAllowed));
    press(&r, "go");
    wait_until("the press", || next_press(&r, &h).is_some());
    assert_eq!(r.ask(&h, A, open()), Ok(Reply::Done));
    assert_eq!(r.ask(&h, A, Request::ClosePanel), Ok(Reply::Done));
    assert_eq!(next_press(&r, &h), None);
    assert_eq!(r.ask(&h, A, open()), Err(HostError::NotAllowed));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn start_job_from_a_press_in_wait_is_busy() {
    let (r, h) = rig(&[]);
    start_job(&r, &h);
    press(&r, "go");
    wait_until("the press", || next_press(&r, &h).is_some());
    let again = Request::StartJob {
        name: "get".into(),
        args: vec![],
    };
    assert_eq!(r.ask(&h, A, again), Err(HostError::Busy));
}

#[test]
fn a_greyed_press_is_dropped_by_wait() {
    let (r, h) = rig(&[]);
    start_job(&r, &h);
    press(&r, "two");
    press(&r, "go");
    let mut grey = button("two");
    grey.off = Some("No".into());
    set_main(&r, &h, grey);
    assert_eq!(next_press(&r, &h).as_deref(), Some("go"));
    assert_eq!(next_press(&r, &h), None);
}

#[test]
fn start_fetch_outside_a_job_is_not_allowed() {
    let s = holding().0;
    let (r, h) = rig(&s.cert_der);
    let fetch = Request::StartFetch(get(&url(&s)));
    assert_eq!(r.ask(&h, A, fetch), Err(HostError::NotAllowed));
    let next = Request::NextPress { job: 7 };
    assert_eq!(r.ask(&h, A, next), Err(HostError::NotAllowed));
    assert!(s.requests().is_empty());
}

#[test]
fn an_unread_fetch_ends_with_the_job() {
    let (s, go, came) = holding();
    let (r, h) = rig(&s.cert_der);
    let job = start_job(&r, &h);
    let fetch = r.send(&h, A, Request::StartFetch(get(&url(&s))));
    came.recv_timeout(WAIT).expect("the fetch started");
    done(&h, job);
    // Asked on the same connection, so the engine has read `done` before it.
    // (A barrier skips that queue, and the reply could still get out.)
    let next = Request::NextPress { job: 7 };
    assert_eq!(r.ask(&h, A, next), Err(HostError::NotAllowed));
    go.send(()).unwrap();
    assert!(
        h.wait_for(
            Duration::from_millis(500),
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == fetch),
        )
        .is_none()
    );
}

#[test]
fn presses_left_when_the_job_ends_reach_on_ui_in_order() {
    let (r, h) = rig(&[]);
    let job = start_job(&r, &h);
    press(&r, "go");
    press(&r, "two");
    press(&r, "go");
    wait_until("the first", || next_press(&r, &h).is_some());
    done(&h, job);
    let (first, node) = ui_call(&h);
    assert_eq!(node, "two");
    done(&h, first);
    assert_eq!(ui_call(&h).1, "go");
}

/// Updating one plugin is nothing to another: its job, its panel and its
/// run are as before.
#[test]
fn a_plugin_update_leaves_the_other_running() {
    const B: &str = "org.example.b";
    let r = Rig::new(&[spec(A), spec(B)], &[], true);
    let h = r.up(&[A, B], &["main"]);
    let tree = UiNode::new("root", UiKind::Column, vec![button("go")]);
    let set = Request::SetPanel {
        panel: "main".into(),
        tree,
    };
    assert_eq!(r.ask(&h, B, set), Ok(Reply::Done));
    r.engine.plugin_test_start_job(B, 7, "get");
    h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Job { .. },
                ..
            }
        )
    })
    .expect("no job call");
    let panel = r.engine.plugin_panel(B, "main");
    assert!(panel.is_some());

    let file = r.dir.path().join("a.dhruvaplugin");
    let wasm = pkg::component("a2");
    let update = pkg::package_named(A, &format!("Net test {A}"), "1.1.0", &wasm, "", None, "MIT");
    std::fs::write(&file, update).unwrap();
    let offer = r.engine.plugin_inspect(&file).unwrap();
    r.engine.plugin_install(offer.token, true, false).unwrap();
    r.engine.plugins_barrier();

    assert_eq!(r.state(B), Some(PluginState::Running));
    assert_eq!(r.engine.plugin_panel(B, "main"), panel);
    // Its job still hears presses.
    let next = r.ask(&h, B, Request::NextPress { job: 7 });
    assert_eq!(next, Ok(Reply::Press(None)));
    assert_eq!(r.strikes(B), 0);
}
