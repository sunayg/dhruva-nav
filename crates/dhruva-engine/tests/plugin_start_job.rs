// SPDX-License-Identifier: GPL-3.0-or-later
//! `jobs.start` (spec §6.3): a press on a panel button starts one of the
//! plugin's own jobs. A fake host plays the plugin host: it makes the
//! request the real host makes from `on-ui`, and answers the calls.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{Engine, HostKind, InstallSource, InstalledPlugin, PluginStore};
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

fn offers() -> Offers {
    Offers {
        layers: vec![],
        panels: vec![PanelInfo {
            id: "main".into(),
            title: "main".into(),
        }],
        commands: vec![
            command("compute", true, false),
            command("go-to", true, true),
            command("peek", false, false),
        ],
        settings_schema: None,
        wants: vec![],
    }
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

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self._dir.path().join("data"))
            .unwrap()
            .strikes(id)
            .len()
    }

    /// A host that has loaded each plugin, each with a panel `main` that
    /// has a button `go`.
    fn up(&self, ids: &[&str]) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers(),
                compiled: None,
                tools: Vec::new(),
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.state(id) == Some(PluginState::Running)
            });
        }
        for id in ids {
            let tree = UiNode::new(
                "root",
                UiKind::Column,
                vec![UiNode::new(
                    "go",
                    UiKind::Button {
                        label: "Go".into(),
                        style: ButtonStyle::Primary,
                    },
                    vec![],
                )],
            );
            let r = self.ask(
                &h,
                id,
                Request::SetPanel {
                    panel: "main".into(),
                    tree,
                },
            );
            assert_eq!(r, Ok(Reply::Done));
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

    fn start(
        &self,
        h: &FakeHost,
        plugin: &str,
        name: &str,
        args: Vec<(String, Value)>,
    ) -> Result<Reply, HostError> {
        self.ask(
            h,
            plugin,
            Request::StartJob {
                name: name.into(),
                args,
            },
        )
    }

    /// The person presses `go`; the host gets the `on-ui` call.
    fn press(&self, h: &FakeHost, plugin: &str) -> CallId {
        self.engine
            .plugin_ui(plugin, "main", "go", UiAction::Press)
            .unwrap();
        let Some(ToHost::Call { id, .. }) =
            h.wait_for(WAIT, |m| is_ui(m) && plugin_of(m) == plugin)
        else {
            panic!("no ui call")
        };
        id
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

type JobCall = (CallId, u64, String, Vec<(String, Value)>);

fn job_call(m: &ToHost) -> Option<JobCall> {
    match m {
        ToHost::Call {
            id,
            call: Call::Job { job, name, args },
            ..
        } => Some((*id, *job, name.clone(), args.clone())),
        _ => None,
    }
}

// ---------------------------------------------------------------- the rules

#[test]
fn a_press_that_starts_a_job_runs_it_after_on_ui_returns() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let ui = r.press(&h, A);
    let got = r.start(
        &h,
        A,
        "compute",
        vec![
            ("steps".into(), Value::Int(3)),
            ("fast".into(), Value::Bool(true)),
        ],
    );
    let Ok(Reply::JobStarted { job }) = got else {
        panic!("not started: {got:?}")
    };
    // It does not run while `on-ui` runs: one call at a time per plugin.
    assert!(
        h.recv(Duration::from_millis(200))
            .is_none_or(|m| !is_job_call(&m))
    );
    r.done(&h, ui);
    let Some(m) = h.wait_for(WAIT, is_job_call) else {
        panic!("the job did not run")
    };
    let (_, j, name, args) = job_call(&m).unwrap();
    assert_eq!(j, job, "the id it was given is the id it runs under");
    assert_eq!(name, "compute");
    assert_eq!(
        args,
        vec![
            ("steps".into(), Value::Int(3)),
            ("fast".into(), Value::Bool(true))
        ]
    );
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn start_is_refused_outside_on_ui() {
    let r = Rig::new(vec![plug(A)]);
    // During init.
    let h = r.hosts.recv_timeout(WAIT).expect("host");
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }));
    h.wait_for(WAIT, is_load).expect("load");
    assert_eq!(
        r.start(&h, A, "compute", vec![]),
        Err(HostError::NotAllowed),
        "from init"
    );
    h.send(&FromHost::Loaded {
        plugin: PluginId(A.into()),
        offers: offers(),
        compiled: None,
        tools: Vec::new(),
    });
    wait_until("running", || r.state(A) == Some(PluginState::Running));
    // Idle.
    assert_eq!(
        r.start(&h, A, "compute", vec![]),
        Err(HostError::NotAllowed),
        "with no call running"
    );
    // From `on-event` (settings changed goes to every plugin).
    r.engine.plugin_set_settings(A, "{}").unwrap();
    let Some(ToHost::Call { id: ev, .. }) = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Event(_),
                ..
            }
        )
    }) else {
        panic!("no event call")
    };
    assert_eq!(
        r.start(&h, A, "compute", vec![]),
        Err(HostError::NotAllowed),
        "from on-event"
    );
    r.done(&h, ev);
    // From a job (started the proper way first).
    let tree = UiNode::new(
        "go",
        UiKind::Button {
            label: "Go".into(),
            style: ButtonStyle::Primary,
        },
        vec![],
    );
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::SetPanel {
                panel: "main".into(),
                tree
            }
        ),
        Ok(Reply::Done)
    );
    let ui = r.press(&h, A);
    assert!(matches!(
        r.start(&h, A, "compute", vec![]),
        Ok(Reply::JobStarted { .. })
    ));
    r.done(&h, ui);
    h.wait_for(WAIT, is_job_call).expect("the job runs");
    assert_eq!(
        r.start(&h, A, "compute", vec![]),
        Err(HostError::NotAllowed),
        "from a job: refused, not busy"
    );
    assert_eq!(r.strikes(A), 0, "a refusal is not a strike");
}

#[test]
fn an_unknown_or_non_job_name_is_refused() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let ui = r.press(&h, A);
    for name in ["nope", "peek", ""] {
        assert!(
            matches!(
                r.start(&h, A, name, vec![]),
                Err(HostError::InvalidInput(_))
            ),
            "{name:?}"
        );
    }
    // The refusals did not use up the one job.
    assert!(matches!(
        r.start(&h, A, "compute", vec![]),
        Ok(Reply::JobStarted { .. })
    ));
    r.done(&h, ui);
    h.wait_for(WAIT, is_job_call).expect("the job runs");
}

#[test]
fn arguments_that_do_not_fit_are_refused() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let ui = r.press(&h, A);
    let at = |lat_deg: f64, lon_deg: f64| Value::Position(LatLon { lat_deg, lon_deg });
    type Case<'a> = (&'a str, &'a str, Vec<(String, Value)>);
    let bad: Vec<Case> = vec![
        (
            "a position for a job that takes none",
            "compute",
            vec![("to".into(), at(1.0, 2.0))],
        ),
        ("no position for a job that needs one", "go-to", vec![]),
        (
            "two positions",
            "go-to",
            vec![("a".into(), at(1.0, 2.0)), ("b".into(), at(1.0, 2.0))],
        ),
        (
            "a position off the globe",
            "go-to",
            vec![("to".into(), at(91.0, 2.0))],
        ),
        (
            "a position that is not a number",
            "go-to",
            vec![("to".into(), at(f64::NAN, 2.0))],
        ),
        (
            "a float that is not a number",
            "compute",
            vec![("x".into(), Value::Float(f64::INFINITY))],
        ),
        (
            "the same name twice",
            "compute",
            vec![("x".into(), Value::Int(1)), ("x".into(), Value::Int(2))],
        ),
        ("an empty name", "compute", vec![("".into(), Value::Int(1))]),
        (
            "a name of control characters",
            "compute",
            vec![("a\u{0}b".into(), Value::Int(1))],
        ),
        (
            "a very long text",
            "compute",
            vec![("t".into(), Value::Text("x".repeat(70_000)))],
        ),
    ];
    for (what, name, args) in bad {
        assert!(
            matches!(r.start(&h, A, name, args), Err(HostError::InvalidInput(_))),
            "{what}"
        );
    }
    // A job that takes a position, given one, is fine; and none was used up.
    assert!(matches!(
        r.start(&h, A, "go-to", vec![("to".into(), at(10.0, 20.0))]),
        Ok(Reply::JobStarted { .. })
    ));
    assert_eq!(r.strikes(A), 0);
    r.done(&h, ui);
    h.wait_for(WAIT, is_job_call).expect("the job runs");
}

#[test]
fn a_second_start_while_one_waits_or_runs_is_busy() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let ui = r.press(&h, A);
    assert!(matches!(
        r.start(&h, A, "compute", vec![]),
        Ok(Reply::JobStarted { .. })
    ));
    // Waiting: `on-ui` has not returned.
    assert_eq!(r.start(&h, A, "compute", vec![]), Err(HostError::Busy));
    assert_eq!(
        r.start(
            &h,
            A,
            "go-to",
            vec![(
                "to".into(),
                Value::Position(LatLon {
                    lat_deg: 1.0,
                    lon_deg: 1.0
                })
            )]
        ),
        Err(HostError::Busy)
    );
    r.done(&h, ui);
    let m = h.wait_for(WAIT, is_job_call).expect("the first job runs");
    let (job_call_id, ..) = job_call(&m).unwrap();
    // Only one job call was ever sent.
    assert_eq!(h.count(is_job_call), 1);
    // The job ends; a new press may start another.
    r.done(&h, job_call_id);
    r.engine.plugins_barrier();
    let ui2 = r.press(&h, A);
    assert!(matches!(
        r.start(&h, A, "compute", vec![]),
        Ok(Reply::JobStarted { .. })
    ));
    r.done(&h, ui2);
    h.wait_for(WAIT, |m| is_job_call(m) && h.count(is_job_call) == 2)
        .expect("the next job runs");
}

#[test]
fn start_needs_no_permission() {
    // `plug` grants nothing: the other tests already show it works. This one
    // names the rule: a revoke of everything changes nothing for `start`.
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let ui = r.press(&h, A);
    assert!(matches!(
        r.start(&h, A, "compute", vec![]),
        Ok(Reply::JobStarted { .. })
    ));
    r.done(&h, ui);
}

// ---------------------------------------------------------------- cancel, crash

#[test]
fn cancel_reaches_a_started_job_and_drops_a_waiting_one() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    // Waiting: cancelled before `on-ui` returns, it never runs.
    let ui = r.press(&h, A);
    let Ok(Reply::JobStarted { job: first }) = r.start(&h, A, "compute", vec![]) else {
        panic!("not started")
    };
    r.engine.plugin_cancel_job(A, first);
    r.engine.plugins_barrier();
    r.done(&h, ui);
    r.engine.plugins_barrier();
    assert!(
        h.wait_for(Duration::from_millis(300), is_job_call)
            .is_none(),
        "a cancelled waiting job does not run"
    );
    // The slot is free again.
    let ui = r.press(&h, A);
    let Ok(Reply::JobStarted { job }) = r.start(&h, A, "compute", vec![]) else {
        panic!("a new job was refused after a cancel")
    };
    assert_ne!(job, first, "ids are not reused");
    r.done(&h, ui);
    h.wait_for(WAIT, is_job_call).expect("the job runs");
    // Running: the host is told, straight away.
    r.engine.plugin_cancel_job(A, job);
    let cancel = h.wait_for(WAIT, |m| matches!(m, ToHost::Cancel { .. }));
    assert_eq!(
        cancel,
        Some(ToHost::Cancel {
            plugin: PluginId(A.into()),
            job
        })
    );
}

#[test]
fn a_plugin_that_crashes_mid_job_gets_a_strike_and_the_engine_stays_healthy() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B]);
    let ui = r.press(&h, A);
    let Ok(Reply::JobStarted { job }) = r.start(&h, A, "compute", vec![]) else {
        panic!("not started")
    };
    r.done(&h, ui);
    let m = h.wait_for(WAIT, is_job_call).expect("the job runs");
    let (call, ..) = job_call(&m).unwrap();
    // Its progress is shown like any job's.
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::Progress {
                job,
                fraction: Some(0.5),
                text: "half".into()
            }
        ),
        Ok(Reply::Done)
    );
    // It traps in the middle.
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "unreachable".into(),
    });
    h.send(&FromHost::CallDone {
        id: call,
        result: Err("trap".into()),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    r.engine.plugins_barrier();
    assert_eq!(r.strikes(A), 1);
    assert_eq!(r.strikes(B), 0);
    assert_eq!(r.state(B), Some(PluginState::Running));
    // The other plugin still starts its own job from its own press.
    let ui = r.press(&h, B);
    assert!(matches!(
        r.start(&h, B, "compute", vec![]),
        Ok(Reply::JobStarted { .. })
    ));
    r.done(&h, ui);
    let m = h.wait_for(WAIT, |m| is_job_call(m) && plugin_of(m) == B);
    assert!(m.is_some(), "B's job runs");
}
