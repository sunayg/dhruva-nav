// SPDX-License-Identifier: GPL-3.0-or-later
//! The jobs the engine keeps for the chips on the chart (panel gaps design,
//! 2026-12-28, §4). A fake host plays the plugin host; the plugin clock is
//! moved by hand.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_core::LatLon as Pos;
use dhruva_engine::plugins::jobs::{JobState, JobView};
use dhruva_engine::plugins::{PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{
    Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore, SimConfig,
};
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
        panels: ["first", "main"]
            .map(|id| PanelInfo {
                id: id.into(),
                title: id.into(),
            })
            .to_vec(),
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
    clock: FakeClock,
    time: PluginTime,
    launcher: FakeLauncher,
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
        let time = PluginTime::test();
        let (launcher, hosts) = FakeLauncher::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time.clone()),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            _dir: dir,
            clock,
            time,
            launcher,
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

    fn advance_ms(&self, ms: u64) {
        self.time.advance(Duration::from_millis(ms));
        self.engine.plugins_barrier();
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
        self.answer_call(h, id, Ok(CallOutput::Done));
    }

    fn answer_call(&self, h: &FakeHost, id: CallId, result: Result<CallOutput, String>) {
        h.send(&FromHost::CallDone { id, result });
    }

    /// A press that starts `compute`, not run yet: the job, and the press.
    fn waiting(&self, h: &FakeHost, plugin: &str) -> (u64, CallId) {
        let ui = self.press(h, plugin);
        match self.start(h, plugin, "compute", vec![]) {
            Ok(Reply::JobStarted { job }) => (job, ui),
            other => panic!("not started: {other:?}"),
        }
    }

    /// The same, running: the job, and its call.
    fn running(&self, h: &FakeHost, plugin: &str) -> (u64, CallId) {
        let (job, ui) = self.waiting(h, plugin);
        self.done(h, ui);
        let m = h
            .wait_for(WAIT, |m| is_job_call(m) && plugin_of(m) == plugin)
            .expect("the job runs");
        self.engine.plugins_barrier();
        let ToHost::Call { id, .. } = m else {
            unreachable!()
        };
        (job, id)
    }

    fn progress(&self, h: &FakeHost, plugin: &str, job: u64, f: f32, text: &str) {
        let r = Request::Progress {
            job,
            fraction: Some(f),
            text: text.into(),
        };
        assert_eq!(self.ask(h, plugin, r), Ok(Reply::Done));
    }

    fn jobs(&self) -> Vec<JobView> {
        self.engine.plugin_jobs()
    }

    /// Wait for the only job to be in this state.
    fn wait_job(&self, state: JobState) -> JobView {
        wait_until(
            &format!("{state:?}"),
            || matches!(self.jobs().as_slice(), [j] if j.state == state),
        );
        self.jobs().remove(0)
    }
}

fn plugin_of(m: &ToHost) -> &str {
    match m {
        ToHost::Call { plugin, .. } => &plugin.0,
        _ => "",
    }
}

fn text(s: &str) -> Result<CallOutput, String> {
    Ok(CallOutput::Value(Value::Text(s.into())))
}

fn jobs_changed(rx: &Receiver<EngineEvent>) -> usize {
    rx.try_iter()
        .filter(|e| matches!(e, EngineEvent::Plugins(PluginEvent::JobsChanged)))
        .count()
}

#[test]
fn a_started_job_waits_then_runs_with_its_progress() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let rx = r.engine.subscribe();
    let (job, ui) = r.waiting(&h, A);
    let j = r.wait_job(JobState::Waiting);
    assert_eq!((j.plugin.as_str(), j.job), (A, job));
    assert_eq!((j.text.as_str(), j.fraction), ("Waiting…", None));
    assert_eq!(jobs_changed(&rx), 1);
    r.done(&h, ui);
    h.wait_for(WAIT, is_job_call).expect("the job runs");
    let j = r.wait_job(JobState::Running);
    assert_eq!(j.text, "", "nothing to say before the plugin says it");
    // Of another job id: not this one's.
    r.progress(&h, A, job + 1, 0.9, "someone else");
    r.progress(&h, A, job, 0.5, " half\n\u{202e}way ");
    let j = r.wait_job(JobState::Running);
    assert_eq!(j.fraction, Some(0.5));
    assert!(j.text.starts_with("half") && j.text.ends_with("way"));
    assert!(!j.text.contains(['\n', '\u{202e}']), "{:?}", j.text);
    r.progress(&h, A, job, 0.6, &"x".repeat(900));
    assert_eq!(r.jobs()[0].text.chars().count(), 200);
}

#[test]
fn a_job_remembers_the_panel_that_was_pressed() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    r.waiting(&h, A);
    // Not the first one the plugin offers.
    assert_eq!(r.jobs()[0].panel.as_deref(), Some("main"));
}

#[test]
fn the_result_text_is_kept_when_done() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let cases = [
        (text("Route ready · 13:28"), "Route ready · 13:28"),
        (text("  "), "Done"),
        (Ok(CallOutput::Done), "Done"),
        (Ok(CallOutput::Value(Value::Int(3))), "Done"),
    ];
    for (result, shown) in cases {
        let (_, call) = r.running(&h, A);
        r.answer_call(&h, call, result);
        let j = r.wait_job(JobState::Done);
        assert_eq!((j.text.as_str(), j.fraction), (shown, None));
    }
}

#[test]
fn an_error_or_a_crash_or_a_host_restart_is_failed() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let (_, call) = r.running(&h, A);
    r.answer_call(&h, call, Err("No wind for those days".into()));
    assert_eq!(r.wait_job(JobState::Failed).text, "No wind for those days");
    let (_, call) = r.running(&h, A);
    r.answer_call(&h, call, Err(String::new()));
    assert_eq!(r.wait_job(JobState::Failed).text, "Stopped");
    // The host dies.
    r.running(&h, A);
    h.die();
    assert_eq!(r.wait_job(JobState::Failed).text, "Stopped");
    // The plugin crashes in the next one. (The old chip is still there.)
    wait_until("the host is gone", || r.launcher.exits() == 1);
    r.engine.plugins_barrier();
    r.advance_ms(31_000);
    let h = r.up(&[A]);
    assert_eq!(r.jobs().len(), 1);
    r.running(&h, A);
    assert_eq!(r.jobs()[0].state, JobState::Running);
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "unreachable".into(),
    });
    assert_eq!(r.wait_job(JobState::Failed).text, "Stopped");
}

#[test]
fn a_cancelled_job_goes_once_it_has_ended() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let (job, call) = r.running(&h, A);
    r.progress(&h, A, job, 0.5, "half");
    r.engine.plugin_cancel_job(A, job);
    assert_eq!(r.wait_job(JobState::Stopping).text, "Stopping…");
    // What it still says does not hide that it is stopping.
    r.progress(&h, A, job, 0.6, "more");
    assert_eq!(r.jobs()[0].text, "Stopping…");
    r.answer_call(&h, call, Err("cancelled".into()));
    wait_until("gone", || r.jobs().is_empty());
    // One that waits goes at once.
    let (job, _ui) = r.waiting(&h, A);
    r.engine.plugin_cancel_job(A, job);
    wait_until("gone", || r.jobs().is_empty());
}

#[test]
fn starting_again_replaces_the_finished_one() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B]);
    let (first, call) = r.running(&h, A);
    r.answer_call(&h, call, text("one"));
    r.wait_job(JobState::Done);
    let (second, call) = r.running(&h, A);
    assert_ne!(first, second);
    assert_eq!(r.jobs().len(), 1);
    assert_eq!(r.jobs()[0].job, second);
    r.answer_call(&h, call, text("two"));
    r.wait_job(JobState::Done);
    // Two plugins: the one that runs comes first, though A's is newer or not.
    let (bs, _) = r.running(&h, B);
    let got: Vec<u64> = r.jobs().iter().map(|j| j.job).collect();
    assert_eq!(got, [bs, second]);
    let (third, call) = r.running(&h, A);
    r.answer_call(&h, call, text("three"));
    wait_until("done", || {
        r.jobs().iter().any(|j| j.state == JobState::Done)
    });
    let got: Vec<u64> = r.jobs().iter().map(|j| j.job).collect();
    assert_eq!(got, [bs, third], "running first, though older");
}

#[test]
fn turning_the_plugin_off_or_removing_it_drops_its_jobs() {
    let r = Rig::new(vec![plug(A), plug(B)]);
    let h = r.up(&[A, B]);
    r.running(&h, A);
    let (_, call) = r.running(&h, B);
    r.answer_call(&h, call, text("ready"));
    wait_until("done", || {
        r.jobs().iter().any(|j| j.state == JobState::Done)
    });
    let rx = r.engine.subscribe();
    r.advance_ms(300);
    r.engine.plugin_set_on(A, false).unwrap();
    wait_until("A's is gone", || {
        r.jobs().iter().all(|j| j.plugin == B) && r.jobs().len() == 1
    });
    assert!(jobs_changed(&rx) >= 1);
    r.engine.plugins_set_master(false);
    wait_until("gone", || r.jobs().is_empty());
}

#[test]
fn a_running_job_cannot_be_dismissed() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let (job, call) = r.running(&h, A);
    r.engine.plugin_dismiss_job(A, job);
    assert_eq!(r.jobs().len(), 1);
    r.answer_call(&h, call, text("ready"));
    r.wait_job(JobState::Done);
    let rx = r.engine.subscribe();
    r.advance_ms(300);
    jobs_changed(&rx);
    r.engine.plugin_dismiss_job(A, job + 1);
    r.engine.plugin_dismiss_job(B, job);
    assert_eq!(r.jobs().len(), 1, "not that one");
    r.advance_ms(300);
    r.engine.plugin_dismiss_job(A, job);
    assert!(r.jobs().is_empty());
    r.engine.plugins_barrier();
    assert_eq!(jobs_changed(&rx), 1);
}

#[test]
fn progress_events_are_at_most_four_a_second_and_the_last_one_arrives() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let (job, _) = r.running(&h, A);
    r.advance_ms(1_000);
    let rx = r.engine.subscribe();
    // 50 a second for a second.
    for i in 1..=50u32 {
        r.progress(&h, A, job, i as f32 / 50.0, &format!("{i} of 50"));
        r.advance_ms(20);
    }
    let n = jobs_changed(&rx);
    assert!((3..=5).contains(&n), "{n} events in a second");
    r.advance_ms(250);
    assert!(n + jobs_changed(&rx) <= 6);
    assert_eq!(r.jobs()[0].text, "50 of 50");
    r.advance_ms(1_000);
    assert_eq!(jobs_changed(&rx), 0, "nothing new, nothing said");
}

/// Anchor and MOB events are the engine's; a plugin that floods it with job
/// progress and panels must not hold them up. (Real time: 100 ms is far more
/// than a tick takes, and far less than anyone notices.)
#[test]
fn a_flood_of_progress_never_delays_an_anchor_or_mob_event() {
    let r = Rig::new(vec![plug(A)]);
    let h = r.up(&[A]);
    let (job, _) = r.running(&h, A);
    let at = Pos {
        lat: 60.0,
        lon: 5.0,
    };
    r.engine.set_boat_gps(true).unwrap();
    r.engine.set_simulator(Some(SimConfig {
        start: at,
        sog_kn: 3.0,
        cog_deg: 90.0,
    }));
    r.engine.arm_anchor(Some(at), 30.0).unwrap();
    let rx = r.engine.subscribe();
    let (engine, clock, time) = (&r.engine, &r.clock, &r.time);
    let (anchors, mobs, worst) = std::thread::scope(|s| {
        let ticks = s.spawn(move || {
            let (mut anchors, mut mobs, mut worst) = (0, 0, Duration::ZERO);
            for i in 0..40 {
                clock.advance(1);
                time.advance(Duration::from_millis(250));
                let t0 = Instant::now();
                engine.tick();
                if i == 20 {
                    engine.mark_mob();
                }
                worst = worst.max(t0.elapsed());
                for e in rx.try_iter() {
                    match e {
                        EngineEvent::Anchor(_) => anchors += 1,
                        EngineEvent::Mob(_) => mobs += 1,
                        _ => {}
                    }
                }
                // Let the flood in between the ticks.
                std::thread::sleep(Duration::from_millis(5));
            }
            (anchors, mobs, worst)
        });
        let mut i = 0u64;
        while !ticks.is_finished() {
            i += 1;
            r.send(
                &h,
                A,
                Request::Progress {
                    job,
                    fraction: Some(0.5),
                    text: format!("{i} {}", "x".repeat(4_000)),
                },
            );
        }
        assert!(i > 200, "only {i} messages: that is no flood");
        ticks.join().unwrap()
    });
    assert!(anchors >= 39, "{anchors} anchor events in 40 ticks");
    assert!(mobs >= 1, "the MOB event came with its press");
    assert!(worst < Duration::from_millis(100), "worst {worst:?}");
}
