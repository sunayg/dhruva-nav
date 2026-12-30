// SPDX-License-Identifier: GPL-3.0-or-later
//! A plugin's button on a tapped place (simpler routing design §6). A fake
//! host plays the plugin host.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::{
    PLACE_PANEL, PlaceButton, PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime,
};
use dhruva_engine::{Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);
const A: &str = "org.a";
const B: &str = "org.b";

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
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
        granted: vec![],
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: 64 << 20,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

fn command(name: &str, is_job: bool, takes_position: bool) -> CommandInfo {
    CommandInfo {
        name: name.into(),
        title: name.into(),
        effect: EffectClass::Computes,
        is_job,
        takes_position,
    }
}

fn offers(commands: Vec<CommandInfo>) -> Offers {
    Offers {
        layers: vec![],
        panels: ["main", "second"]
            .into_iter()
            .map(|id| PanelInfo {
                id: id.into(),
                title: id.into(),
                menu: id == "main",
            })
            .collect(),
        commands,
        settings_schema: None,
        wants: vec![],
    }
}

/// One place button, `here`, and a job.
fn usual() -> Vec<CommandInfo> {
    vec![
        command("here", false, true),
        command("compute", true, false),
    ]
}

fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

fn is_ui(m: &ToHost) -> bool {
    matches!(
        m,
        ToHost::Call {
            call: Call::Ui { .. },
            ..
        }
    )
}

fn is_job_call(m: &ToHost) -> bool {
    matches!(
        m,
        ToHost::Call {
            call: Call::Job { .. },
            ..
        }
    )
}

struct Rig {
    _dir: TempDir,
    hosts: Receiver<FakeHost>,
    engine: Engine,
    next_req: Mutex<u64>,
}

impl Rig {
    fn new(plugins: Vec<InstalledPlugin>) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        {
            let store = PluginStore::open(&data).unwrap();
            for p in &plugins {
                store.upsert(p).unwrap();
            }
        }
        let clock = FakeClock::new();
        let (launcher, hosts) = FakeLauncher::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher));
        cfg.plugin_hooks = PluginHooks {
            time: Some(PluginTime::test()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            _dir: dir,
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

    /// A host that has loaded each plugin, each with a panel `main` that
    /// has a button `go`.
    fn up(&self, ids: &[&str]) -> FakeHost {
        self.up_with(ids, |_| usual())
    }

    fn up_with(&self, ids: &[&str], commands: impl Fn(&str) -> Vec<CommandInfo>) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            let commands = commands(&plugin.0);
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers(commands),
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

    fn send(&self, h: &FakeHost, plugin: &str, request: Request) -> u64 {
        let n = {
            let mut g = self.next_req.lock().unwrap();
            *g += 1;
            *g
        };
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

    fn done(&self, h: &FakeHost, id: CallId) {
        h.send(&FromHost::CallDone {
            id,
            result: Ok(CallOutput::Done),
        });
    }
}

fn plugin_of(m: &ToHost) -> &str {
    match m {
        ToHost::Call { plugin, .. } => &plugin.0,
        _ => "",
    }
}

// ---------------------------------------------------------------- helpers

fn events(rx: &Receiver<EngineEvent>) -> Vec<PluginEvent> {
    rx.try_iter()
        .filter_map(|e| match e {
            EngineEvent::Plugins(p) => Some(p),
            _ => None,
        })
        .collect()
}

impl Rig {
    fn shown(&self) -> Vec<(String, String)> {
        self.engine
            .plugin_place_buttons()
            .into_iter()
            .map(|b| (b.plugin, b.command))
            .collect()
    }

    fn press_place(&self, plugin: &str, command: &str) -> Result<(), dhruva_engine::EngineError> {
        self.engine
            .plugin_press_place(plugin, command, here(), Some("Old Quay".into()))
    }

    /// The `on-ui` call the host gets next.
    fn ui_call(&self, h: &FakeHost) -> (CallId, String, String, UiAction) {
        let Some(ToHost::Call {
            id,
            call:
                Call::Ui {
                    panel,
                    node,
                    action,
                },
            ..
        }) = h.wait_for(WAIT, is_ui)
        else {
            panic!("no ui call")
        };
        (id, panel, node, action)
    }
}

fn here() -> dhruva_core::LatLon {
    dhruva_core::LatLon {
        lat: 48.5,
        lon: -4.25,
    }
}

fn ids(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect()
}

// ---------------------------------------------------------------- tests

#[test]
fn a_press_arrives_as_a_place() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    assert_eq!(
        r.engine.plugin_place_buttons(),
        vec![PlaceButton {
            plugin: A.into(),
            command: "here".into(),
            title: "here".into(),
        }]
    );
    r.press_place(A, "here").unwrap();
    let (_, panel, node, action) = r.ui_call(&h);
    assert_eq!((panel.as_str(), node.as_str()), (PLACE_PANEL, "here"));
    assert_eq!(PLACE_PANEL, "chart-place");
    assert_eq!(
        action,
        UiAction::SetPosition(PickedPlace {
            at: LatLon {
                lat_deg: 48.5,
                lon_deg: -4.25
            },
            name: Some("Old Quay".into()),
        })
    );
}

#[test]
fn a_place_press_may_open_a_panel_and_start_a_job() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let rx = r.engine.subscribe();
    r.press_place(A, "here").unwrap();
    let (ui, ..) = r.ui_call(&h);
    assert_eq!(
        r.ask(&h, A, Request::OpenPanel("second".into())),
        Ok(Reply::Done)
    );
    let got = r.ask(
        &h,
        A,
        Request::StartJob {
            name: "compute".into(),
            args: vec![],
        },
    );
    assert!(matches!(got, Ok(Reply::JobStarted { .. })), "{got:?}");
    assert!(events(&rx).contains(&PluginEvent::OpenPanel {
        plugin: A.into(),
        panel: "second".into()
    }));
    r.done(&h, ui);
    assert!(
        h.wait_for(WAIT, is_job_call).is_some(),
        "the job did not run"
    );
}

#[test]
fn a_job_or_a_command_without_a_place_is_no_button() {
    let r = Rig::new(vec![plug(A)]);
    let _h = r.up_with(&[A], |_| {
        vec![
            command("job-there", true, true),
            command("plain", false, false),
            command("job", true, false),
        ]
    });
    assert_eq!(r.shown(), vec![]);
    for name in ["job-there", "plain", "job", "nothing"] {
        assert!(r.press_place(A, name).is_err(), "{name}");
    }
}

#[test]
fn the_third_button_is_left_out() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let _h = r.up_with(&[A, B], |id| {
        let mut c = vec![command("job", true, true)];
        let names: &[&str] = if id == A {
            &["zulu", "alpha", "third"]
        } else {
            &["b"]
        };
        c.extend(names.iter().map(|n| command(n, false, true)));
        c
    });
    // By plugin, then the order the plugin offered them.
    assert_eq!(r.shown(), ids(&[(A, "zulu"), (A, "alpha"), (B, "b")]));
    assert!(r.press_place(A, "third").is_err());
}

#[test]
fn a_stopped_plugin_has_no_button() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B]);
    r.engine.plugin_set_on(A, false).unwrap();
    wait_until("A has no button", || r.shown() == ids(&[(B, "here")]));
    assert!(r.press_place(A, "here").is_err());
    assert!(r.press_place("org.none", "here").is_err());
    // Nothing was queued: the next call the host gets is B's.
    r.press_place(B, "here").unwrap();
    let Some(ToHost::Call { plugin, .. }) = h.wait_for(WAIT, is_ui) else {
        panic!("no ui call")
    };
    assert_eq!(plugin.0, B);
    // And nothing waits for A to run again.
    r.engine.plugin_set_on(A, true).unwrap();
    r.engine.plugins_barrier();
    assert!(
        h.wait_for(Duration::from_millis(200), |m| is_ui(m)
            && plugin_of(m) == A)
            .is_none()
    );
}

#[test]
fn no_panel_may_be_named_chart_place() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.hosts.recv_timeout(WAIT).expect("a host was launched");
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    let mut o = offers(usual());
    o.panels[0].id = "chart-place".into();
    h.send(&FromHost::Loaded {
        plugin,
        offers: o,
        compiled: None,
    });
    wait_until("A stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert_eq!(r.shown(), vec![]);
}

#[test]
fn a_place_off_the_globe_is_refused() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    for (lat, lon) in [
        (90.5, 0.0),
        (0.0, 180.5),
        (f64::NAN, 0.0),
        (0.0, f64::INFINITY),
    ] {
        let at = dhruva_core::LatLon { lat, lon };
        assert!(
            r.engine.plugin_press_place(A, "here", at, None).is_err(),
            "{lat} {lon}"
        );
    }
    let long = "x".repeat(MAX_LABEL_CHARS + 1);
    assert!(
        r.engine
            .plugin_press_place(A, "here", here(), Some(long))
            .is_err()
    );
    // None of them reached the plugin.
    r.engine
        .plugin_press_place(A, "here", here(), None)
        .unwrap();
    let (.., action) = r.ui_call(&h);
    assert!(matches!(action, UiAction::SetPosition(p) if p.name.is_none() && p.at.lat_deg == 48.5));
}
