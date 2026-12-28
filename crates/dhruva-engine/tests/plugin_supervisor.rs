// SPDX-License-Identifier: GPL-3.0-or-later
//! The plugin supervisor against a fake host (plan Task 7).
//!
//! Every duration the supervisor uses (back-off, heartbeat, load time-out,
//! the ten-minute windows) comes from a test clock, so these tests take
//! milliseconds. Only the anchor-latency and `push_fix` checks use real
//! time, with wide margins.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/synth_charts.rs"]
mod synth;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use common::{FakeClock, fix_at};
use dhruva_core::LatLon as CoreLatLon;
use dhruva_engine::plugins::assist::{AssistRefused, AssistState};
use dhruva_engine::plugins::{
    ExitReason, HostMemory, PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime,
    StorageHook,
};
use dhruva_engine::{
    Engine, EngineEvent, HostKind, InstallSource, InstalledPlugin, PluginStore, SimConfig,
};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use serde::Serialize;
use tempfile::TempDir;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(10);

/// Most tests share the process. The ones that measure memory or time hold
/// the write side, so nothing else runs beside them.
static GATE: RwLock<()> = RwLock::new(());

#[allow(dead_code)]
enum Gate {
    Shared(RwLockReadGuard<'static, ()>),
    Alone(RwLockWriteGuard<'static, ()>),
}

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

fn plug(id: &str, perms: &[Permission]) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: "1.0.0".into(),
        sha256: [1; 32],
        key: None,
        source: InstallSource::File,
        on: true,
        granted: perms.to_vec(),
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: 64 << 20,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

const A: &str = "org.a";
const B: &str = "org.b";

fn offers() -> Offers {
    Offers {
        layers: vec![LayerInfo {
            id: "ring".into(),
            name: "Ring".into(),
        }],
        panels: vec![PanelInfo {
            id: "main".into(),
            title: "Main".into(),
        }],
        commands: vec![],
        settings_schema: None,
        wants: vec![EventKind::Fix],
    }
}

fn loaded(id: &str) -> FromHost {
    FromHost::Loaded {
        plugin: PluginId(id.into()),
        offers: offers(),
        compiled: None,
        tools: Vec::new(),
    }
}

fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

fn is_fix_call_for(id: &'static str) -> impl Fn(&ToHost) -> bool {
    move |m| matches!(m, ToHost::Call { plugin, call: Call::Event(Event::Fix(_)), .. } if plugin.0 == id)
}

fn is_ping(m: &ToHost) -> bool {
    matches!(m, ToHost::Ping { .. })
}

struct Rig {
    _gate: Gate,
    dir: TempDir,
    clock: FakeClock,
    time: PluginTime,
    launcher: FakeLauncher,
    hosts: Receiver<FakeHost>,
    engine: Engine,
    rx: Receiver<EngineEvent>,
    events: Mutex<Vec<PluginEvent>>,
    anchors: Mutex<usize>,
    worst_tick: Mutex<Duration>,
}

impl Rig {
    fn new(plugins: Vec<InstalledPlugin>) -> Rig {
        Self::build(plugins, false, |_| {})
    }

    fn alone(plugins: Vec<InstalledPlugin>) -> Rig {
        Self::build(plugins, true, |_| {})
    }

    fn build_with_code(plugins: Vec<InstalledPlugin>, code: Arc<dyn PluginCode>) -> Rig {
        Self::build_inner(plugins, false, |_| {}, Some(code), None, None)
    }

    /// A rig whose file workers call `hook` (plugin id, task) before each
    /// file task: a test blocks in it to make the disk slow.
    fn with_storage_hook(plugins: Vec<InstalledPlugin>, alone: bool, hook: StorageHook) -> Rig {
        Self::build_inner(plugins, alone, |_| {}, None, Some(hook), None)
    }

    /// A rig whose `chart-query` reads `charts` (and runs under `limits`).
    fn with_charts(
        plugins: Vec<InstalledPlugin>,
        charts: Arc<dyn dhruva_engine::plugins::chart_query::ChartData>,
        limits: Option<dhruva_engine::plugins::chart_query::Limits>,
    ) -> Rig {
        Self::build_inner(plugins, false, |_| {}, None, None, Some((charts, limits)))
    }

    fn build(
        plugins: Vec<InstalledPlugin>,
        alone: bool,
        before_open: impl FnOnce(&FakeLauncher),
    ) -> Rig {
        Self::build_inner(plugins, alone, before_open, None, None, None)
    }

    fn build_inner(
        plugins: Vec<InstalledPlugin>,
        alone: bool,
        before_open: impl FnOnce(&FakeLauncher),
        code: Option<Arc<dyn PluginCode>>,
        storage_hook: Option<StorageHook>,
        charts: Option<(
            Arc<dyn dhruva_engine::plugins::chart_query::ChartData>,
            Option<dhruva_engine::plugins::chart_query::Limits>,
        )>,
    ) -> Rig {
        let gate = if alone {
            Gate::Alone(GATE.write().unwrap_or_else(|e| e.into_inner()))
        } else {
            Gate::Shared(GATE.read().unwrap_or_else(|e| e.into_inner()))
        };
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
        before_open(&launcher);
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time.clone()),
            code: Some(code.unwrap_or_else(|| Arc::new(FakeCode))),
            storage_hook,
            charts: charts.as_ref().map(|c| c.0.clone()),
            chart_limits: charts.and_then(|c| c.1),
            ..Default::default()
        };
        let engine = common::open(cfg);
        let rx = engine.subscribe();
        Rig {
            _gate: gate,
            dir,
            clock,
            time,
            launcher,
            hosts,
            engine,
            rx,
            events: Mutex::new(Vec::new()),
            anchors: Mutex::new(0),
            worst_tick: Mutex::new(Duration::ZERO),
        }
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn host(&self) -> FakeHost {
        self.hosts.recv_timeout(WAIT).expect("a host was launched")
    }

    /// Move the plugin clock and wait until the supervisor has seen it.
    fn advance(&self, secs: u64) {
        self.time.advance(Duration::from_secs(secs));
        self.engine.plugins_barrier();
    }

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self.data()).unwrap().strikes(id).len()
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

    fn wait_state(&self, id: &str, f: impl Fn(&PluginState) -> bool) {
        wait_until(&format!("state of {id}"), || {
            self.state(id).as_ref().is_some_and(&f)
        });
    }

    fn drain(&self) {
        for ev in self.rx.try_iter() {
            match ev {
                EngineEvent::Plugins(p) => self.events.lock().unwrap().push(p),
                EngineEvent::Anchor(_) => *self.anchors.lock().unwrap() += 1,
                _ => {}
            }
        }
    }

    fn events(&self) -> Vec<PluginEvent> {
        self.drain();
        self.events.lock().unwrap().clone()
    }

    fn wait_event(&self, what: &str, f: impl Fn(&PluginEvent) -> bool) {
        wait_until(what, || self.events().iter().any(&f));
    }

    fn restarted_names(&self) -> Vec<Vec<String>> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                PluginEvent::HostRestarted { names } => Some(names),
                _ => None,
            })
            .collect()
    }

    /// A host that has loaded `ids`, all Running.
    fn up(&self, ids: &[&str]) -> FakeHost {
        let h = self.host();
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&loaded(&plugin.0));
        }
        for id in ids {
            self.wait_state(id, |s| *s == PluginState::Running);
        }
        h
    }

    fn fix(&self) {
        self.engine.push_fix(fix_at(start(), &self.clock));
    }

    /// Anchor watch with a simulator that drags: an `Anchor` event on every
    /// tick.
    fn arm_dragging_anchor(&self) {
        self.engine.set_boat_gps(true).unwrap();
        self.engine.set_simulator(Some(SimConfig {
            start: start(),
            sog_kn: 3.0,
            cog_deg: 90.0,
        }));
        self.engine.arm_anchor(Some(start()), 30.0).unwrap();
    }

    /// One engine second. Records how long `tick` took.
    fn tick(&self) {
        self.clock.advance(1);
        let t0 = Instant::now();
        self.engine.tick();
        let dt = t0.elapsed();
        {
            let mut w = self.worst_tick.lock().unwrap();
            *w = (*w).max(dt);
        }
        self.drain();
    }

    /// Wait until every host that ended has been seen by the supervisor.
    fn settle(&self) {
        let end = std::time::Instant::now() + WAIT;
        while self.launcher.exits() < self.launcher.launches() && std::time::Instant::now() < end {
            std::thread::yield_now();
        }
        self.engine.plugins_barrier();
    }

    /// Move the clock in steps of 2 s (a Ping each), waiting after each step
    /// until the auto-answering host's Pong has been handled: the host is
    /// alive, only slow in real time.
    fn advance_alive(&self, steps: u32) {
        for _ in 0..steps {
            let before = self.engine.plugin_pongs();
            self.advance(2);
            let end = std::time::Instant::now() + WAIT;
            while self.engine.plugin_pongs() == before && std::time::Instant::now() < end {
                std::thread::yield_now();
            }
            self.engine.plugins_barrier();
        }
    }

    /// The host died (our `die`), the plugin that was running is named; then
    /// wait out `backoff_s` and take the next host.
    fn restart_after(&self, backoff_s: u64) -> FakeHost {
        self.settle();
        // The reader thread may still be telling the supervisor of the
        // death: if no host comes, the back-off has not started yet.
        for _ in 0..20 {
            self.advance(backoff_s);
            // Generous: a second advance while the new host is still starting
            // would let its heartbeat run out and count an extra death.
            if let Ok(h) = self.hosts.recv_timeout(Duration::from_secs(10)) {
                return h;
            }
        }
        self.host()
    }
}

fn start() -> CoreLatLon {
    CoreLatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

fn rss_bytes() -> u64 {
    let s = std::fs::read_to_string("/proc/self/statm").unwrap();
    let pages: u64 = s.split_whitespace().nth(1).unwrap().parse().unwrap();
    pages * 4096
}

// ---------------------------------------------------------------- blame

#[test]
fn host_death_with_one_running_plugin_gives_strike_and_names_it() {
    let r = Rig::new(vec![plug(A, &[Permission::Position]), plug(B, &[])]);
    let h = r.up(&[A, B]);
    r.fix();
    h.wait_for(WAIT, is_fix_call_for(A))
        .expect("a gets the fix");
    r.launcher.set_exit(ExitReason::Crashed);
    h.die();
    wait_until("strike", || r.strikes(A) == 1);
    assert_eq!(r.strikes(B), 0);
    r.wait_event("host restarted", |e| {
        *e == PluginEvent::HostRestarted {
            names: vec![A.to_string()],
        }
    });
    // Not turned off by one strike, and back after the back-off.
    assert!(!matches!(r.state(A), Some(PluginState::TurnedOff { .. })));
    let _h2 = r.restart_after(1);
}

#[test]
fn host_death_with_two_running_plugins_gives_no_strike_and_names_both() {
    let r = Rig::new(vec![
        plug(A, &[Permission::Position]),
        plug(B, &[Permission::Position]),
    ]);
    let h = r.up(&[A, B]);
    r.fix();
    h.wait_for(WAIT, is_fix_call_for(A)).expect("a");
    h.wait_for(WAIT, is_fix_call_for(B)).expect("b");
    r.launcher.set_exit(ExitReason::Crashed);
    h.die();
    r.wait_event("host restarted", |e| {
        *e == PluginEvent::HostRestarted {
            names: vec![A.to_string(), B.to_string()],
        }
    });
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.strikes(B), 0);
}

#[test]
fn three_strikes_in_ten_minutes_turn_plugin_off() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let mut h = r.up(&[A]);
    for (n, backoff) in [(1, 1u64), (2, 5), (3, 0)] {
        r.fix();
        h.wait_for(WAIT, is_fix_call_for(A)).expect("fix call");
        r.launcher.set_exit(ExitReason::Crashed);
        h.die();
        wait_until("strike", || r.strikes(A) == n);
        if backoff > 0 {
            h = r.restart_after(backoff);
            h.wait_for(WAIT, is_load).expect("reloaded");
            h.send(&loaded(A));
            r.wait_state(A, |s| *s == PluginState::Running);
        }
    }
    r.wait_state(
        A,
        |s| matches!(s, PluginState::TurnedOff { reason } if reason.contains("3 times")),
    );
    // Off for good: written to the store, and no host is started for it.
    assert!(
        !PluginStore::open(&r.data())
            .unwrap()
            .get(A)
            .unwrap()
            .unwrap()
            .on
    );
    r.advance(1000);
    assert_eq!(r.launcher.launches(), 3);
}

#[test]
fn strikes_more_than_ten_minutes_apart_do_not_turn_plugin_off() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let mut h = r.up(&[A]);
    for n in 1..=3 {
        r.fix();
        h.wait_for(WAIT, is_fix_call_for(A)).expect("fix call");
        r.launcher.set_exit(ExitReason::Crashed);
        h.die();
        wait_until("strike", || r.strikes(A) == n);
        h = r.restart_after(360);
        h.wait_for(WAIT, is_load).expect("reloaded");
        h.send(&loaded(A));
        r.wait_state(A, |s| *s == PluginState::Running);
    }
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn five_unclear_deaths_turn_all_plugins_off() {
    let r = Rig::new(vec![plug(A, &[Permission::Position]), plug(B, &[])]);
    let mut h = r.up(&[A, B]);
    r.launcher.set_exit(ExitReason::Unknown);
    for (n, backoff) in [(1, 1u64), (2, 5), (3, 30), (4, 300), (5, 0)] {
        h.die();
        if backoff > 0 {
            h = r.restart_after(backoff);
            h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
                .expect("hello");
            for _ in 0..2 {
                let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                    panic!("load")
                };
                h.send(&loaded(&plugin.0));
            }
            r.wait_state(A, |s| *s == PluginState::Running);
        }
        let _ = n;
    }
    for id in [A, B] {
        r.wait_state(id, |s| matches!(s, PluginState::TurnedOff { .. }));
    }
    assert!(r.engine.plugins_status().notice.is_some());
    r.advance(2000);
    assert_eq!(r.launcher.launches(), 5);
    // Unclear deaths are nobody's fault.
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn foreground_system_kills_count_as_unclear_deaths() {
    let r = Rig::new(vec![plug(A, &[])]);
    let mut h = r.up(&[A]);
    r.launcher.set_exit(ExitReason::KilledBySystem);
    for backoff in [1u64, 5, 30, 300, 0] {
        h.die();
        if backoff > 0 {
            h = r.restart_after(backoff);
            let _ = h.wait_for(WAIT, is_load).expect("load");
            h.send(&loaded(A));
            r.wait_state(A, |s| *s == PluginState::Running);
        }
    }
    r.wait_state(A, |s| matches!(s, PluginState::TurnedOff { .. }));
}

#[test]
fn system_kill_is_never_a_strike() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    r.fix();
    h.wait_for(WAIT, is_fix_call_for(A)).expect("call");
    r.launcher.set_exit(ExitReason::KilledBySystem);
    h.die();
    r.wait_event("restart", |e| {
        matches!(e, PluginEvent::HostRestarted { .. })
    });
    assert_eq!(r.strikes(A), 0);

    // In the background the host is not restarted at all, and the death is
    // not counted.
    let h = r.restart_after(1);
    h.wait_for(WAIT, is_load).expect("load");
    h.send(&loaded(A));
    r.wait_state(A, |s| *s == PluginState::Running);
    r.engine.set_foreground(false);
    r.fix();
    r.launcher.set_exit(ExitReason::KilledBySystem);
    h.die();
    r.settle();
    r.advance(30);
    assert_eq!(r.launcher.launches(), 2, "no restart in the background");
    assert_eq!(r.strikes(A), 0);
    r.engine.set_foreground(true);
    let _h = r.host();
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn restart_backoff_is_1_5_30_then_300_seconds() {
    // `Stuck` exits are normal restarts: no strike, not unclear, but still
    // spaced by the back-off.
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let mut h = r.up(&[A]);
    r.launcher.set_exit(ExitReason::Stuck);
    for (n, delay) in [1u64, 5, 30, 300, 300, 300].into_iter().enumerate() {
        r.fix();
        h.wait_for(WAIT, is_fix_call_for(A)).expect("call");
        h.die();
        wait_until("death seen", || r.restarted_names().len() == n + 1);
        r.advance(delay - 1);
        assert_eq!(r.launcher.launches(), n + 1, "not before {delay} s");
        r.advance(1);
        h = r.host();
        h.wait_for(WAIT, is_load).expect("load");
        h.send(&loaded(A));
        r.wait_state(A, |s| *s == PluginState::Running);
        assert_eq!(r.launcher.launches(), n + 2);
    }
    assert_eq!(r.strikes(A), 0, "a stuck exit is not a strike");
    assert_eq!(r.state(A), Some(PluginState::Running));
}

// ---------------------------------------------------------------- heartbeat, memory, background

#[test]
fn heartbeat_timeout_kills_and_restarts_in_foreground_only() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    h.ctl()
        .auto_pong
        .store(false, std::sync::atomic::Ordering::SeqCst);
    // A ping every 2 s, answered twice.
    for _ in 0..2 {
        let before = r.engine.plugin_pongs();
        r.advance(2);
        let Some(ToHost::Ping { n }) = h.wait_for(WAIT, is_ping) else {
            panic!("no ping")
        };
        h.send(&FromHost::Pong { n });
        // The Pong travels through a socket and a thread: wait for it.
        wait_until("pong handled", || r.engine.plugin_pongs() > before);
    }
    assert_eq!(r.launcher.kills(), 0);
    // Silent for 8 s: still alive. At 10 s: killed.
    for _ in 0..4 {
        r.advance(2);
    }
    assert_eq!(r.launcher.kills(), 0, "8 s of silence is not yet dead");
    r.advance(2);
    wait_until("killed", || r.launcher.kills() == 1);
    // Back after the back-off.
    let h2 = r.restart_after(1);
    h2.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    h2.ctl()
        .auto_pong
        .store(false, std::sync::atomic::Ordering::SeqCst);
    // In the background: no pings, no kill, however long.
    r.engine.set_foreground(false);
    for _ in 0..20 {
        r.advance(10);
    }
    assert_eq!(r.launcher.kills(), 1);
    assert_eq!(h2.count(is_ping), 0);
}

#[test]
fn host_over_memory_budget_is_killed_and_biggest_plugin_struck() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let _h = r.up(&[A, B]);
    // Budget: 2 x 128 MiB + 256 MiB.
    r.launcher.set_memory(Some(HostMemory {
        total_bytes: 2 << 30,
        per_plugin: vec![(A.to_string(), 1500 << 20), (B.to_string(), 100 << 20)],
    }));
    r.advance(5);
    wait_until("killed", || r.launcher.kills() == 1);
    wait_until("strike", || r.strikes(A) == 1);
    assert_eq!(r.strikes(B), 0);
}

#[test]
fn host_whose_memory_stays_unknown_is_restarted_without_a_strike() {
    let r = Rig::build(vec![plug(A, &[])], false, |l| l.set_pid(4242));
    let _h = r.up(&[A]);
    r.launcher.set_memory(None);
    // Each step is 6 s: one memory reading (every 5 s), the host answers pings.
    r.advance_alive(3);
    r.advance_alive(3);
    assert_eq!(r.launcher.kills(), 0, "two readings are not enough");
    r.advance_alive(3);
    wait_until("killed", || r.launcher.kills() == 1);
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn unknown_memory_without_a_pid_is_left_alone() {
    // The Linux launcher reads /proc/<pid>; a launcher that has no pid has
    // no memory either (the in-process test launcher): nothing to check.
    let r = Rig::new(vec![plug(A, &[])]);
    let _h = r.up(&[A]);
    r.launcher.set_memory(None);
    for _ in 0..5 {
        r.advance_alive(3);
    }
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn host_under_memory_budget_is_left_alone() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let _h = r.up(&[A, B]);
    r.launcher.set_memory(Some(HostMemory {
        total_bytes: 500 << 20,
        per_plugin: vec![],
    }));
    r.advance(5);
    assert_eq!(r.launcher.kills(), 0);
}

#[test]
fn background_pause_is_not_a_fault() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    r.arm_dragging_anchor();
    let h = r.up(&[A]);
    h.ctl()
        .auto_pong
        .store(false, std::sync::atomic::Ordering::SeqCst);
    r.engine.set_foreground(false);
    h.wait_for(WAIT, |m| matches!(m, ToHost::Pause))
        .expect("paused");
    let before = *r.anchors.lock().unwrap();
    // The host is silent for 60 s while the app is in the background.
    for _ in 0..12 {
        r.time.advance(Duration::from_secs(5));
        r.tick();
    }
    r.engine.plugins_barrier();
    assert_eq!(r.launcher.kills(), 0);
    assert_eq!(r.strikes(A), 0);
    assert_eq!(h.count(is_ping), 0);
    assert!(
        *r.anchors.lock().unwrap() >= before + 10,
        "anchor events keep coming"
    );
    // Back in front: it is not judged for the time it was away.
    r.engine.set_foreground(true);
    h.wait_for(WAIT, |m| matches!(m, ToHost::Resume))
        .expect("resumed");
    r.engine.plugins_barrier();
    assert_eq!(r.launcher.kills(), 0);
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.state(A), Some(PluginState::Running));
}

// ---------------------------------------------------------------- bad messages

fn request(plugin: &str, request: Request) -> FromHost {
    FromHost::Request {
        plugin: PluginId(plugin.into()),
        req: ReqId(1),
        request,
    }
}

/// A layer message the engine refuses outright: a layer id that is empty.
/// (A layer with NaN points is no longer one: since plan Task 14 the engine
/// drops those features and counts them, and neither the host nor the plugin
/// pays for it; see `bad_feature_dropped_and_counted` in `plugin_layers.rs`.)
/// A message a working host never sends: a panel 17 levels deep (the frame
/// does not decode). A bad layer id is not one: that only gets
/// `invalid-input`, see `plugin_panels.rs`.
fn bad_layer_id() -> Request {
    let mut n = UiNode::new("n", UiKind::Column, vec![]);
    for _ in 1..17 {
        n = UiNode::new("n", UiKind::Column, vec![n]);
    }
    Request::SetPanel {
        panel: "main".into(),
        tree: n,
    }
}

/// A host that speaks another protocol version (a stale host program next to
/// a new app) is refused at `Hello`: the plugins that wanted it say why, it
/// is killed and not started again, nothing is loaded, nobody is struck, and
/// the engine goes on.
#[test]
fn a_host_of_another_protocol_version_is_refused_cleanly() {
    for version in [PROTOCOL_VERSION - 1, PROTOCOL_VERSION + 1] {
        let r = Rig::build(vec![plug(A, &[]), plug(B, &[])], false, |l| {
            l.set_hello_version(version);
        });
        let h = r.host();
        wait_until("killed", || r.launcher.kills() == 1);
        r.settle();
        for id in [A, B] {
            r.wait_state(id, |s| {
                matches!(s, PluginState::TurnedOff { reason }
                    if reason == "The plugin host is the wrong version")
            });
            assert_eq!(r.strikes(id), 0, "{id}");
        }
        assert!(
            h.all().iter().all(|m| !is_load(m)),
            "nothing is loaded into a host of the wrong version"
        );
        // Never restarted: the version will not change.
        r.advance(60);
        assert_eq!(r.launcher.launches(), 1);
        r.engine.tick();
    }
}

#[test]
fn bad_message_kills_host_and_strikes_named_plugin() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up(&[A, B]);
    // A second `Loaded` for a running plugin: a working host never sends it,
    // and it names A.
    h.send(&loaded(A));
    wait_until("killed", || r.launcher.kills() == 1);
    wait_until("strike", || r.strikes(A) == 1);
    assert_eq!(r.strikes(B), 0);
}

#[test]
fn request_for_a_plugin_the_host_does_not_run_kills_host_and_strikes_nobody() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    h.send(&request("org.nobody", Request::ReadFix));
    wait_until("killed", || r.launcher.kills() == 1);
    r.engine.plugins_barrier();
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.strikes("org.nobody"), 0);
}

#[test]
fn garbage_bytes_kill_the_host() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    let mut frame = 5u32.to_le_bytes().to_vec();
    frame.extend_from_slice(&[0xff; 5]);
    h.send_raw(&frame);
    wait_until("killed", || r.launcher.kills() == 1);
}

// ---------------------------------------------------------------- start check, JIT, store

#[test]
fn start_check_three_deaths_while_loading_starts_all_off() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    r.launcher.set_exit(ExitReason::Crashed);
    let mut h = r.host();
    for delay in [1u64, 5, 0] {
        // Both loads, so both plugins are loading when the host dies: with
        // only the first sent, it alone would be struck.
        h.wait_for(WAIT, is_load).expect("first load starts");
        h.wait_for(WAIT, is_load).expect("second load starts");
        h.die();
        if delay > 0 {
            h = r.restart_after(delay);
        }
    }
    for id in [A, B] {
        r.wait_state(id, |s| matches!(s, PluginState::TurnedOff { .. }));
    }
    assert!(r.engine.plugins_status().notice.is_some());
    r.advance(2000);
    assert_eq!(r.launcher.launches(), 3);
    // Two plugins were loading each time: nobody is struck.
    assert_eq!(r.strikes(A) + r.strikes(B), 0);
}

#[test]
fn jit_failure_leaves_plugins_off_with_one_notice() {
    let r = Rig::build(vec![plug(A, &[])], false, |l| l.set_jit_ok(false));
    wait_until("notice", || {
        r.engine.plugins_status().notice.as_deref() == Some("Plugins need a newer phone system")
    });
    r.advance(1000);
    assert_eq!(r.launcher.launches(), 0, "no host is started");
    assert_eq!(r.launcher.jit_calls(), 1, "the probe runs once");
    // The reason is kept: a UI that subscribes late still finds it.
    assert_eq!(
        r.engine.plugins_off_reason().as_deref(),
        Some("Plugins need a newer phone system")
    );
    // The rest of the engine runs normally.
    r.fix();
    assert!(r.engine.last_fix().is_some());
}

#[test]
fn no_launcher_shows_plugin_host_not_found() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = common::open(common::config(dir.path(), &clock));
    assert_eq!(
        e.plugins_status().error.as_deref(),
        Some("Plugin host not found")
    );
}

#[test]
fn disabled_plugins_start_nothing() {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let (launcher, _hosts) = FakeLauncher::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
    cfg.plugins_disabled = true;
    let e = common::open(cfg);
    assert!(e.plugin_states().is_empty());
    assert_eq!(launcher.launches(), 0);
    assert!(!dir.path().join("data/plugins.sqlite").exists());
}

#[test]
fn bad_plugin_store_starts_with_plugins_off_and_an_error_text() {
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("plugins.sqlite"), b"this is not a database").unwrap();
    let clock = FakeClock::new();
    let (launcher, _hosts) = FakeLauncher::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
    let e = common::open(cfg);
    let err = e.plugins_status().error.expect("an error text");
    assert!(err.contains("plugin"), "{err}");
    assert_eq!(launcher.launches(), 0);
    // The engine itself works.
    e.push_fix(fix_at(start(), &clock));
    assert!(e.last_fix().is_some());
}

#[test]
fn a_bad_row_is_skipped_and_reported_by_id() {
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    {
        let s = PluginStore::open(&data).unwrap();
        s.upsert(&plug(A, &[])).unwrap();
        s.upsert(&plug(B, &[])).unwrap();
    }
    {
        let c = rusqlite::Connection::open(data.join("plugins.sqlite")).unwrap();
        c.execute("UPDATE plugins SET host = 'nonsense' WHERE id = ?1", [B])
            .unwrap();
    }
    let clock = FakeClock::new();
    let (launcher, hosts) = FakeLauncher::new();
    let mut cfg = common::config(dir.path(), &clock);
    cfg.plugin_launcher = Some(Arc::new(launcher.clone()));
    cfg.plugin_hooks = PluginHooks {
        time: Some(PluginTime::test()),
        code: Some(Arc::new(FakeCode)),
        ..Default::default()
    };
    let e = common::open(cfg);
    wait_until("status", || {
        e.plugins_status().skipped == vec![B.to_string()]
    });
    let _h = hosts.recv_timeout(WAIT).expect("a still runs");
}

// ---------------------------------------------------------------- what the host says

#[test]
fn a_fault_and_the_calls_that_follow_are_one_strike() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    r.fix();
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, is_fix_call_for(A)) else {
        panic!("call")
    };
    let fault = FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "unreachable".into(),
    };
    h.send(&fault);
    h.send(&FromHost::CallDone {
        id,
        result: Err("trap".into()),
    });
    // A second fault for a plugin that is already stopped is not a strike.
    h.send(&fault);
    r.wait_state(A, |s| matches!(s, PluginState::Stopped { .. }));
    r.engine.plugins_barrier();
    assert_eq!(r.strikes(A), 1);
    assert_eq!(r.launcher.kills(), 0, "a fault does not kill the host");
}

#[test]
fn a_fault_while_loading_then_load_failed_is_one_strike() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Deadline,
        text: "init too slow".into(),
    });
    h.send(&FromHost::LoadFailed {
        plugin: PluginId(A.into()),
        text: "init too slow".into(),
    });
    r.wait_state(
        A,
        |s| matches!(s, PluginState::Stopped { reason } if reason.contains("init")),
    );
    r.engine.plugins_barrier();
    assert_eq!(r.strikes(A), 1);
}

#[test]
fn load_failed_alone_is_stopped_without_a_strike() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    h.send(&FromHost::LoadFailed {
        plugin: PluginId(A.into()),
        text: "bad import".into(),
    });
    r.wait_state(A, |s| matches!(s, PluginState::Stopped { .. }));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn requests_during_init_are_answered_at_once_and_content_is_checked_at_loaded() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    let ask = |n: u64, request| {
        h.send(&FromHost::Request {
            plugin: PluginId(A.into()),
            req: ReqId(n),
            request,
        })
    };
    // During init: a read the plugin may make, a layer it will not offer,
    // and a layer it will.
    ask(10, Request::ReadFix);
    ask(11, Request::RemoveLayer("not-offered".into()));
    ask(12, Request::RemoveLayer("ring".into()));
    // `init` waits for these answers, so they come before `Loaded`.
    let mut replies = Vec::new();
    for _ in 0..3 {
        let Some(ToHost::Reply { req, result }) =
            h.wait_for(WAIT, |m| matches!(m, ToHost::Reply { .. }))
        else {
            panic!("no answer before Loaded")
        };
        replies.push((req, result));
    }
    replies.sort_by_key(|(r, _)| r.0);
    assert!(
        matches!(replies[0].1, Ok(Reply::Fix(_))),
        "{:?}",
        replies[0]
    );
    assert_eq!(replies[1].1, Ok(Reply::Done), "provisional ok");
    assert_eq!(replies[2].1, Ok(Reply::Done), "provisional ok");
    h.send(&loaded(A));
    r.wait_state(A, |s| *s == PluginState::Running);
    r.settle();
    // The unoffered one is dropped: nobody is struck, nothing is killed,
    // and no second answer comes.
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.kills(), 0);
    assert_eq!(h.count(is_reply), 3);
}

#[test]
fn a_permission_gated_read_during_init_is_refused_at_once() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    h.send(&FromHost::Request {
        plugin: PluginId(A.into()),
        req: ReqId(5),
        request: Request::ReadFix,
    });
    let Some(ToHost::Reply { result, .. }) =
        h.wait_for(WAIT, |m| matches!(m, ToHost::Reply { .. }))
    else {
        panic!("no answer")
    };
    assert_eq!(result, Err(HostError::NotAllowed));
}

#[test]
fn held_content_is_dropped_if_the_load_fails() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    h.send(&request(A, Request::RemoveLayer("ring".into())));
    h.wait_for(WAIT, is_reply).expect("provisional answer");
    h.send(&FromHost::LoadFailed {
        plugin: PluginId(A.into()),
        text: "no".into(),
    });
    r.wait_state(A, |s| matches!(s, PluginState::Stopped { .. }));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn too_many_requests_during_init_get_busy_and_nothing_is_killed() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    for i in 0..70 {
        h.send(&FromHost::Request {
            plugin: PluginId(A.into()),
            req: ReqId(i),
            request: Request::RemoveLayer("x".into()),
        });
    }
    // 64 are held; the other 6 are told `busy`. No kill, no strike.
    wait_until("6 busy", || h.count(is_busy) == 6);
    r.engine.plugins_barrier();
    assert_eq!(r.launcher.kills(), 0);
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn requests_over_100_a_second_are_rate_limited() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    for i in 0..150 {
        h.send(&FromHost::Request {
            plugin: PluginId(A.into()),
            req: ReqId(i),
            request: Request::ReadFix,
        });
    }
    wait_until("150 replies", || {
        h.count(|m| matches!(m, ToHost::Reply { .. })) == 150
    });
    let limited = h
        .all()
        .iter()
        .filter(|m| {
            matches!(
                m,
                ToHost::Reply {
                    result: Err(HostError::RateLimited),
                    ..
                }
            )
        })
        .count();
    assert_eq!(limited, 50);
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn load_carries_settings_and_permissions_and_limits() {
    let mut p = plug(A, &[Permission::Position, Permission::Notices]);
    p.revoked = vec![Permission::Notices];
    p.memory_bytes = 64 << 20;
    let r = Rig::new(vec![p]);
    // Settings are read when the plugin is loaded: change them, then let the
    // host restart and look at the next `Load`.
    let h = r.up(&[A]);
    r.engine.plugin_set_settings(A, "{\"x\":2}").unwrap();
    let Some(ToHost::Call { call, plugin, .. }) = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Event(Event::SettingsChanged { .. }),
                ..
            }
        )
    }) else {
        panic!("settings event")
    };
    assert_eq!(plugin.0, A);
    assert_eq!(
        call,
        Call::Event(Event::SettingsChanged {
            settings_json: "{\"x\":2}".into()
        })
    );
    r.launcher.set_exit(ExitReason::Stuck);
    h.die();
    let h2 = r.restart_after(1);
    let Some(ToHost::Load {
        settings_json,
        permissions,
        limits,
        ..
    }) = h2.wait_for(WAIT, is_load)
    else {
        panic!("load")
    };
    assert_eq!(settings_json, "{\"x\":2}");
    assert_eq!(permissions, vec![Permission::Position]);
    assert_eq!(limits.memory_bytes, 64 << 20);
    assert_eq!(limits.quick_ms, 2000);
}

#[test]
fn settings_changed_goes_to_every_plugin_even_one_that_did_not_ask() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up(&[A, B]);
    r.engine.plugin_set_settings(B, "{}").unwrap();
    h.wait_for(WAIT, |m| {
        matches!(m, ToHost::Call { plugin, call: Call::Event(Event::SettingsChanged { .. }), .. } if plugin.0 == B)
    })
    .expect("b is told although it wants only fixes");
}

#[test]
fn load_that_never_finishes_is_killed_after_180_seconds_with_a_strike() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    let Some(ToHost::Load { plugin: second, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("second load")
    };
    // `second` answers, the first one does not.
    h.send(&loaded(&second.0));
    r.engine.plugins_barrier();
    r.advance_alive(89);
    assert_eq!(r.launcher.kills(), 0, "178 s is not yet 180 s");
    r.advance(2);
    wait_until("killed", || r.launcher.kills() == 1);
    // The one that did not answer is struck.
    wait_until("strike", || r.strikes(A) + r.strikes(B) == 1);
    let first = if r.strikes(A) == 1 { A } else { B };
    assert_ne!(first, second.0);
}

// ---------------------------------------------------------------- the anchor path

fn flat_deep_panel_frame() -> Vec<u8> {
    // Mirrors the enum positions of `FromHost` and `Request`: only the
    // variant numbers matter here.
    #[derive(Serialize)]
    enum MFrom {
        _H,
        _L,
        _LF,
        _CD,
        _F,
        Request {
            plugin: PluginId,
            req: ReqId,
            request: MReq,
        },
    }
    #[derive(Serialize)]
    enum MReq {
        _Log,
        _SetLayer,
        _RemoveLayer,
        SetPanel {
            panel: String,
            tree: Vec<(String, UiKind, u32)>,
        },
    }
    // 100,000 nodes, each the only child of the one before.
    let n = 100_000usize;
    let tree: Vec<(String, UiKind, u32)> = (0..n)
        .map(|i| ("n".to_string(), UiKind::Column, u32::from(i + 1 < n)))
        .collect();
    let body = postcard::to_allocvec(&MFrom::Request {
        plugin: PluginId(A.into()),
        req: ReqId(1),
        request: MReq::SetPanel {
            panel: "main".into(),
            tree,
        },
    })
    .unwrap();
    let mut frame = (body.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(&body);
    frame
}

/// The case; returns the slowest `tick` seen (the timing is checked by
/// `hostile_host_never_delays_anchor_timing`, not here).
fn hostile_host_never_delays_anchor_case() -> Duration {
    let r = Rig::alone(vec![plug(A, &[Permission::Position]), plug(B, &[])]);
    r.arm_dragging_anchor();
    let rss0 = {
        // Warm up: the first ticks allocate.
        for _ in 0..5 {
            r.tick();
        }
        rss_bytes()
    };
    let mut h = r.up(&[A, B]);

    // 1. A frame length of 16 MiB + 1.
    h.send_raw(&(MAX_FRAME_BYTES + 1).to_le_bytes());
    for _ in 0..3 {
        r.tick();
    }
    wait_until("killed 1", || r.launcher.kills() == 1);
    h = r.restart_after(1);
    h.wait_for(WAIT, is_load).expect("reloaded");
    h.send(&loaded(A));
    h.wait_for(WAIT, is_load).expect("b loaded");
    h.send(&loaded(B));

    // 2. A panel 100,000 levels deep.
    h.send_raw(&flat_deep_panel_frame());
    for _ in 0..3 {
        r.tick();
    }
    wait_until("killed 2", || r.launcher.kills() == 2);
    h = r.restart_after(5);
    h.wait_for(WAIT, is_load).expect("reloaded");
    h.send(&loaded(A));
    h.wait_for(WAIT, is_load).expect("b loaded");
    h.send(&loaded(B));
    r.wait_state(A, |s| *s == PluginState::Running);

    // 3. A panel 17 levels deep (a bad id is only refused now: Task 21).
    h.send(&request(A, bad_layer_id()));
    for _ in 0..3 {
        r.tick();
    }
    wait_until("killed 3", || r.launcher.kills() == 3);
    h = r.restart_after(30);
    h.wait_for(WAIT, is_load).expect("reloaded");
    h.send(&loaded(A));
    h.wait_for(WAIT, is_load).expect("b loaded");
    h.send(&loaded(B));
    r.wait_state(A, |s| *s == PluginState::Running);

    // 4. A request for a plugin it does not run.
    h.send(&request("org.stranger", Request::ReadFix));
    for _ in 0..3 {
        r.tick();
    }
    wait_until("killed 4", || r.launcher.kills() == 4);
    h = r.restart_after(300);
    h.wait_for(WAIT, is_load).expect("reloaded");
    h.send(&loaded(A));
    h.wait_for(WAIT, is_load).expect("b loaded");
    h.send(&loaded(B));
    r.wait_state(A, |s| *s == PluginState::Running);

    // 5. The host stops reading for 30 s while 10,000 fixes arrive.
    h.ctl()
        .auto_pong
        .store(false, std::sync::atomic::Ordering::SeqCst);
    h.pause_reading();
    for i in 0..10_000 {
        r.fix();
        if i % 500 == 0 {
            r.tick();
        }
    }
    for _ in 0..30 {
        r.time.advance(Duration::from_secs(1));
        r.tick();
    }
    wait_until("killed 5", || r.launcher.kills() == 5);
    r.engine.plugins_barrier();
    let _h = r.restart_after(300);

    for _ in 0..5 {
        r.tick();
    }
    let worst = *r.worst_tick.lock().unwrap();
    assert!(
        *r.anchors.lock().unwrap() >= 15,
        "anchor events kept coming: {}",
        r.anchors.lock().unwrap()
    );
    // The 10,000 device fixes sit on the anchor and then stop, so the watch
    // ends in an alarm state (the engine's own rule), never in silence.
    let st = r.engine.anchor_state();
    assert!(st.is_alarm(), "anchor state {st:?}");
    let grown = rss_bytes().saturating_sub(rss0);
    assert!(grown < 32 << 20, "memory grew by {grown} bytes");
    worst
}

#[test]
fn hostile_host_never_delays_anchor() {
    hostile_host_never_delays_anchor_case();
}

#[test]
#[ignore = "timing: cargo test --release -p dhruva-engine --test plugin_supervisor -- --ignored"]
fn hostile_host_never_delays_anchor_timing() {
    let worst = hostile_host_never_delays_anchor_case();
    assert!(
        worst < Duration::from_millis(1500),
        "slowest tick took {worst:?}"
    );
}

/// The case; returns the time taken and the limit for it.
fn engine_never_blocks_case() -> (Duration, Duration) {
    let r = Rig::alone(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    h.pause_reading();
    // Fill what the socket can hold, then push fast.
    for _ in 0..200 {
        r.fix();
    }
    let t0 = Instant::now();
    for _ in 0..100_000 {
        r.fix();
    }
    let took = t0.elapsed();

    // The same pushes on an engine with no plugins at all. In a debug build
    // 100,000 `push_fix` calls take about a second on their own (the
    // variation and the events), so the plugin system may add at most a
    // little to that; in a release build the plain limit of 1 s holds.
    let base = {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugins_disabled = true;
        let e = common::open(cfg);
        let _rx = e.subscribe();
        for _ in 0..200 {
            e.push_fix(fix_at(start(), &clock));
        }
        let t0 = Instant::now();
        for _ in 0..100_000 {
            e.push_fix(fix_at(start(), &clock));
        }
        t0.elapsed()
    };
    let limit = if cfg!(debug_assertions) {
        base + base / 2 + Duration::from_millis(300)
    } else {
        Duration::from_secs(1)
    };
    // And the host is still there, not waited for.
    assert_eq!(r.launcher.kills(), 0);
    (took, limit)
}

#[test]
fn engine_never_blocks_when_host_stops_reading() {
    // All 100,000 pushes return (a push that waited for the host would hang
    // here); how fast is `engine_never_blocks_when_host_stops_reading_timing`.
    engine_never_blocks_case();
}

#[test]
#[ignore = "timing: cargo test --release -p dhruva-engine --test plugin_supervisor -- --ignored"]
fn engine_never_blocks_when_host_stops_reading_timing() {
    let (took, limit) = engine_never_blocks_case();
    assert!(
        took < limit,
        "100,000 push_fix took {took:?}, limit {limit:?}"
    );
}

// ---------------------------------------------------------------- fix round 1

/// About 640 KB on the wire, valid in every way: 4 features of 10,000 points.
fn big_layer() -> Request {
    let feature = || Feature {
        id: None,
        details: None,
        role: ColourRole::Primary,
        geometry: Geometry::Polyline {
            points: vec![
                LatLon {
                    lat_deg: 1.0,
                    lon_deg: 2.0,
                };
                10_000
            ],
            width_mm: 0.3,
            style: LineStyle::Solid,
            label: None,
        },
    };
    Request::SetLayer(LayerData {
        times: Vec::new(),
        layer: "ring".into(),
        features: vec![feature(), feature(), feature(), feature()],
    })
}

#[test]
fn flood_of_large_valid_requests_during_init_get_busy_and_nothing_is_killed() {
    // B1: the host never says Loaded and sends valid, large requests. They
    // are held until `Loaded`; the held bytes are capped, and going over the
    // cap gets `busy` for that request, with no kill and no strike. (A count cap of 64 would
    // let 64 x 640 KB x decode growth sit in memory for 180 s.)
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    h.wait_for(WAIT, is_load).expect("load");
    for _ in 0..40 {
        h.send(&request(A, big_layer()));
    }
    // About 640 KB each: the 4 MiB cap holds a few, the rest are told `busy`.
    wait_until("some busy", || h.count(is_busy) > 0);
    r.engine.plugins_barrier();
    assert_eq!(r.launcher.kills(), 0);
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn call_done_from_the_other_host_clears_nothing_of_the_gpl_hosts_plugin() {
    // B2: call ids come from one counter; a host may only answer its own.
    let mut b = plug(B, &[]);
    b.host = HostKind::Other;
    let r = Rig::new(vec![plug(A, &[Permission::Position]), b]);
    let hg = r.host();
    let ho = r.host();
    hg.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    ho.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    hg.wait_for(WAIT, is_load).expect("load a");
    hg.send(&loaded(A));
    ho.wait_for(WAIT, is_load).expect("load b");
    ho.send(&loaded(B));
    r.wait_state(A, |s| *s == PluginState::Running);
    r.wait_state(B, |s| *s == PluginState::Running);
    r.fix();
    let Some(ToHost::Call { id, .. }) = hg.wait_for(WAIT, is_fix_call_for(A)) else {
        panic!("fix call")
    };
    // The other host answers a call that is not its own.
    ho.send(&FromHost::CallDone {
        id,
        result: Ok(CallOutput::Done),
    });
    r.engine.plugins_barrier();
    // A's call is still running: no second call may go out.
    r.advance(3);
    r.fix();
    r.advance(3);
    r.engine.plugins_barrier();
    assert_eq!(
        hg.count(is_fix_call_for(A)),
        1,
        "the first call is still running"
    );
}

#[test]
fn memory_kill_without_a_per_plugin_report_strikes_nobody() {
    // B3: production reports only the host's total. Blaming the plugin with
    // the biggest *cap* would strike an innocent one.
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let _h = r.up(&[A, B]);
    r.launcher.set_memory(Some(HostMemory {
        total_bytes: 2 << 30,
        per_plugin: vec![],
    }));
    r.advance(5);
    wait_until("killed", || r.launcher.kills() == 1);
    // The death is processed; then look at the strikes.
    r.settle();
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.strikes(B), 0);
}

// ---------------------------------------------------------------- fix round 3

const C: &str = "org.c";
const D: &str = "org.d";

fn other(id: &str) -> InstalledPlugin {
    let mut p = plug(id, &[]);
    p.host = HostKind::Other;
    p
}

fn is_busy(m: &ToHost) -> bool {
    matches!(
        m,
        ToHost::Reply {
            result: Err(HostError::Busy),
            ..
        }
    )
}

fn is_reply(m: &ToHost) -> bool {
    matches!(m, ToHost::Reply { .. })
}

#[test]
fn held_bytes_over_the_host_total_get_busy_and_strike_nobody() {
    // Three plugins of the Other host never finish loading and each holds
    // about 3.7 MiB. Each is under its own cap, but together they are over the
    // total for the host: the last requests are told `busy`; the host is
    // not killed and no plugin is struck.
    let r = Rig::new(vec![other(A), other(B), other(C)]);
    let ho = r.host();
    ho.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    for _ in 0..3 {
        ho.wait_for(WAIT, is_load).expect("load");
    }
    for id in [A, B, C] {
        for _ in 0..3 {
            ho.send(&request(id, big_layer()));
        }
    }
    wait_until("some busy", || ho.count(is_busy) > 0);
    r.settle();
    assert_eq!(r.launcher.kills(), 0);
    for id in [A, B, C] {
        assert_eq!(r.strikes(id), 0, "{id} is not to blame");
    }
}

#[test]
fn over_budget_held_bytes_on_the_other_host_never_touch_the_gpl_host() {
    let r = Rig::new(vec![plug(A, &[]), other(B), other(C), other(D)]);
    let hg = r.host();
    let ho = r.host();
    hg.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    ho.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    hg.wait_for(WAIT, is_load).expect("load a");
    for _ in 0..3 {
        ho.wait_for(WAIT, is_load).expect("load");
    }
    // The GPL plugin holds about 3.7 MiB, under its cap.
    for _ in 0..3 {
        hg.send(&request(A, big_layer()));
    }
    for id in [B, C, D] {
        for _ in 0..3 {
            ho.send(&request(id, big_layer()));
        }
    }
    wait_until("busy on the other host", || ho.count(is_busy) > 0);
    r.settle();
    assert_eq!(r.launcher.kills(), 0);
    assert_eq!(hg.count(is_busy), 0);
    for id in [A, B, C, D] {
        assert_eq!(r.strikes(id), 0, "{id} is not to blame");
    }
    // The GPL host and its plugin are as they were: load finishes and the
    // held requests are answered.
    hg.send(&loaded(A));
    r.wait_state(A, |s| *s == PluginState::Running);
    wait_until("held requests answered", || hg.count(is_reply) == 3);
}

struct BigCode;

impl PluginCode for BigCode {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        Ok(vec![0u8; 14 * 1024 * 1024 + 512 * 1024])
    }
    fn compiled(&self, _id: &str, _sha: &[u8; 32]) -> Option<Vec<u8>> {
        Some(vec![1u8; 1024 * 1024])
    }
}

#[test]
fn load_leaves_out_the_cache_when_wasm_and_cache_will_not_fit_a_frame() {
    let r = Rig::build_with_code(vec![plug(A, &[])], Arc::new(BigCode));
    let h = r.host();
    h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
        .expect("hello");
    let Some(ToHost::Load {
        compiled,
        first_run,
        ..
    }) = h.wait_for(WAIT, is_load)
    else {
        panic!("the load was never sent")
    };
    assert_eq!(compiled, None);
    assert!(first_run);
}

// ---------------------------------------------------------- storage and files

/// A gate the file workers wait at: a stuck disk. `open` lets them go.
struct Disk {
    open: Mutex<bool>,
    /// Tasks that have reached it.
    reached: std::sync::atomic::AtomicUsize,
    cv: std::sync::Condvar,
}

impl Disk {
    fn stuck() -> Arc<Disk> {
        Arc::new(Disk {
            open: Mutex::new(false),
            reached: std::sync::atomic::AtomicUsize::new(0),
            cv: std::sync::Condvar::new(),
        })
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.cv.notify_all();
    }

    /// A hook that holds every task of `plugin` until the disk opens.
    fn hook_for(self: &Arc<Disk>, plugin: &'static str) -> StorageHook {
        let d = self.clone();
        Arc::new(
            move |p: &str, task: &str, _f: Option<&dhruva_engine::plugins::storage::Folder>| {
                if p == plugin && task != "open" {
                    d.reached.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let mut g = d.open.lock().unwrap();
                    while !*g {
                        g = d.cv.wait(g).unwrap();
                    }
                }
            },
        )
    }
}

fn storage_write(plugin: &str, req: u64, data: Vec<u8>) -> FromHost {
    FromHost::Request {
        plugin: PluginId(plugin.into()),
        req: ReqId(req),
        request: Request::Storage(StorageOp::Write {
            name: format!("f{req}.bin"),
            offset: 0,
            data,
        }),
    }
}

/// A plugin floods storage while its disk is stuck: the anchor watch goes on
/// raising its alarm (spec §10.3: file work never runs on the engine's
/// threads), the supervisor still answers, and the queue is bounded.
#[test]
fn a_storage_flood_on_a_stuck_disk_never_delays_the_anchor() {
    let disk = Disk::stuck();
    let r = Rig::with_storage_hook(
        vec![plug(A, &[Permission::Position]), plug(B, &[])],
        true,
        disk.hook_for(A),
    );
    r.arm_dragging_anchor();
    for _ in 0..5 {
        r.tick();
    }
    let h = r.up(&[A, B]);
    let before = *r.anchors.lock().unwrap();
    // 1 MiB writes, as fast as the host can send them (the rate limit and
    // the queue bounds are the engine's to hold).
    let mut req = 100;
    for round in 0..20 {
        for _ in 0..40 {
            req += 1;
            h.send(&storage_write(A, req, vec![7; MAX_FILE_PART_BYTES]));
        }
        r.tick();
        if round % 5 == 0 {
            r.engine.plugins_barrier();
        }
    }
    // The stuck plugin holds one worker and a short queue, no more.
    let (running, waiting) = r.engine.plugin_file_counts(A);
    assert!(running <= 1, "running {running}");
    assert!(waiting <= 8, "waiting {waiting}");
    // The other plugin's files still work, and the supervisor answers.
    h.send(&storage_write(B, 5000, b"b".to_vec()));
    let ans = h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Reply { req, .. } if req.0 == 5000),
    );
    assert!(
        matches!(
            ans,
            Some(ToHost::Reply {
                result: Ok(Reply::Done),
                ..
            })
        ),
        "{ans:?}"
    );
    for _ in 0..5 {
        r.tick();
    }
    assert!(
        *r.anchors.lock().unwrap() >= before + 10,
        "anchor events kept coming: {}",
        r.anchors.lock().unwrap()
    );
    // The boat is dragging: the alarm is up, never silence.
    assert!(r.engine.anchor_state().is_alarm());
    // Writes that did not fit were told "busy", at once.
    let busy = h.count(|m| {
        matches!(
            m,
            ToHost::Reply {
                result: Err(HostError::Busy),
                ..
            }
        )
    });
    assert!(busy > 0, "the excess was refused");
    disk.open();
    wait_until("the file workers are idle", || {
        r.engine.plugin_file_pool_idle()
    });
}

/// The first part of a big field, as the host sends it: the head and 1 MiB of
/// values, for a field of 9 MB (so more parts would follow).
fn field_part(plugin: &str, req: u64, upload: u32, dataset: &str) -> FromHost {
    FromHost::Request {
        plugin: PluginId(plugin.into()),
        req: ReqId(req),
        request: Request::FieldPart(FieldPart {
            upload,
            seq: 0,
            head: Some(FieldHead {
                replaces: None,
                meta: FieldMeta {
                    dataset: dataset.into(),
                    quantity: FieldQuantity::PressureMslPa,
                    level: FieldLevel::Surface,
                    part: 0,
                    run_time_ms: 0,
                    valid_times_ms: vec![0],
                    source: "flood".into(),
                },
                area: Bbox {
                    south_deg: 0.0,
                    west_deg: 0.0,
                    north_deg: 10.0,
                    east_deg: 10.0,
                },
                columns: 1500,
                rows: 1500,
            }),
            values_le: vec![0u8; MAX_FIELD_PART_BYTES],
        }),
    }
}

/// A plugin floods the field store with parts of fields while its disk is
/// stuck, and then without a stuck disk: the anchor watch goes on raising its
/// alarm (field work never runs on the engine's threads), the supervisor still
/// answers other plugins, the queue is bounded, and what was begun and never
/// committed is bounded and dropped when the plugin is stopped.
#[test]
fn host_flooding_field_parts_never_delays_anchor_alarm() {
    let disk = Disk::stuck();
    let r = Rig::with_storage_hook(
        vec![plug(A, &[Permission::Position]), plug(B, &[])],
        true,
        disk.hook_for(A),
    );
    r.arm_dragging_anchor();
    for _ in 0..5 {
        r.tick();
    }
    let h = r.up(&[A, B]);
    let before = *r.anchors.lock().unwrap();
    // 1 MiB parts, each opening a new upload, as fast as the host can send
    // them (the queue bounds are the engine's to hold).
    let mut req = 100;
    for round in 0..20 {
        for _ in 0..40 {
            req += 1;
            h.send(&field_part(A, req, req as u32, &format!("flood{req}")));
        }
        r.tick();
        if round % 5 == 0 {
            r.engine.plugins_barrier();
        }
    }
    // The stuck plugin holds one worker and a short queue, no more.
    let (running, waiting) = r.engine.plugin_file_counts(A);
    assert!(running <= 1, "running {running}");
    assert!(waiting <= 8, "waiting {waiting}");
    // The other plugin's field calls still work, and the supervisor answers.
    h.send(&FromHost::Request {
        plugin: PluginId(B.into()),
        req: ReqId(5000),
        request: Request::FieldsList,
    });
    let ans = h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Reply { req, .. } if req.0 == 5000),
    );
    assert!(
        matches!(
            ans,
            Some(ToHost::Reply {
                result: Ok(Reply::Fields(_)),
                ..
            })
        ),
        "{ans:?}"
    );
    for _ in 0..5 {
        r.tick();
    }
    assert!(
        *r.anchors.lock().unwrap() >= before + 10,
        "anchor events kept coming: {}",
        r.anchors.lock().unwrap()
    );
    // The boat is dragging: the alarm is up, never silence.
    assert!(r.engine.anchor_state().is_alarm());
    // Parts that did not fit the queue were told "busy", at once.
    let busy = h.count(|m| {
        matches!(
            m,
            ToHost::Reply {
                result: Err(HostError::Busy),
                ..
            }
        )
    });
    assert!(busy > 0, "the excess was refused");
    // The disk comes back: what was queued runs. A plugin never has more
    // than two uploads half sent, and never more than its half of the
    // budget is counted.
    disk.open();
    wait_until("the file workers are idle", || {
        r.engine.plugin_file_pool_idle()
    });
    let fields = r.engine.plugin_fields().expect("a field store");
    assert!(
        fields.pending_uploads() <= 2,
        "pending {}",
        fields.pending_uploads()
    );
    assert!(fields.plugin_bytes(A) <= fields.budget().plugin_disk_bytes());
    // A plugin that is turned off drops what it began.
    r.engine.plugin_set_on(A, false).expect("off");
    wait_until("the half-sent fields are dropped", || {
        fields.pending_uploads() == 0 && fields.disk_used() == 0
    });
    let left: Vec<_> = std::fs::read_dir(fields.dir()).unwrap().collect();
    assert!(left.is_empty(), "spill files left: {left:?}");
    assert!(r.engine.anchor_state().is_alarm());
}

/// A plugin that is stopped while its disk call is stuck gets no answer when
/// the call ends: it would reach whatever runs under its name next.
#[test]
fn an_answer_from_a_stopped_run_is_never_sent() {
    let disk = Disk::stuck();
    let r = Rig::with_storage_hook(vec![plug(A, &[])], false, disk.hook_for(A));
    let h = r.up(&[A]);
    h.send(&storage_write(A, 77, b"x".to_vec()));
    wait_until("the call is on a worker", || {
        r.engine.plugin_file_counts(A).0 == 1
    });
    r.engine.plugin_set_on(A, false).unwrap();
    r.wait_state(A, |s| *s == PluginState::Off);
    disk.open();
    wait_until("the worker is free", || r.engine.plugin_file_pool_idle());
    r.engine.plugins_barrier();
    assert_eq!(
        h.count(|m| matches!(m, ToHost::Reply { req, .. } if req.0 == 77)),
        0,
        "no answer to a stopped run"
    );
}

/// A plugin that starts while the file pool is full (here: its own share of
/// it is taken by calls of the run before, stuck on a slow disk) is not
/// stopped for good. It stays `Starting`, tries again, and loads when there
/// is room.
#[test]
fn a_full_file_pool_keeps_a_plugin_starting_until_its_folder_opens() {
    let disk = Disk::stuck();
    let r = Rig::with_storage_hook(vec![plug(A, &[])], false, disk.hook_for(A));
    let h = r.up(&[A]);
    // One call on the worker and eight waiting: the plugin's whole share.
    for n in 0..12 {
        h.send(&storage_write(A, 100 + n, b"x".to_vec()));
    }
    wait_until("its share of the pool is full", || {
        r.engine.plugin_file_counts(A) == (1, 8)
    });
    // The one on the worker must be stuck on the disk by now: one that only
    // just left the queue ends at once when its plugin goes off, and the
    // share is free again (#206).
    wait_until("a call is stuck on the disk", || {
        disk.reached.load(std::sync::atomic::Ordering::SeqCst) == 1
    });
    // Off and on: the new run needs the pool to open its folder.
    r.engine.plugin_set_on(A, false).unwrap();
    r.wait_state(A, |s| *s == PluginState::Off);
    r.engine.plugin_set_on(A, true).unwrap();
    r.wait_state(A, |s| *s == PluginState::Starting);
    // However often it tries, it is not stopped, and no `Load` goes out.
    let loads = h.count(is_load);
    // (The host's answers are waited for: the clock must not run past its
    // heartbeat, or it is replaced and the `Load` goes to the next one.)
    for _ in 0..10 {
        r.advance_alive(1);
        assert_eq!(r.state(A), Some(PluginState::Starting));
    }
    assert_eq!(h.count(is_load), loads, "no load while its folder is shut");
    // The disk answers; the pool drains; the next try opens the folder.
    disk.open();
    wait_until("the pool has drained", || {
        r.engine.plugin_file_counts(A) == (0, 0)
    });
    wait_until("the plugin is loaded again", || {
        r.advance_alive(1);
        h.count(is_load) > loads
    });
    let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
        panic!("no load")
    };
    h.send(&loaded(&plugin.0));
    r.wait_state(A, |s| *s == PluginState::Running);
}

// ---------------------------------------------------------------- chart-query

fn chart_request(plugin: &str, req: u64, segments: usize, lon_span: f64) -> FromHost {
    let seg = |i: usize| ChartSegment {
        from: LatLon {
            lat_deg: 50.05,
            lon_deg: 5.005 + i as f64 * 1e-6,
        },
        to: LatLon {
            lat_deg: 50.05,
            lon_deg: 5.005 + lon_span,
        },
    };
    FromHost::Request {
        plugin: PluginId(plugin.into()),
        req: ReqId(req),
        request: Request::ChartCheck {
            segments: (0..segments).map(seg).collect(),
            options: ChartOptions {
                min_depth_m: 5.0,
                clearance_m: 0.0,
            },
        },
    }
}

fn reply_to(h: &FakeHost, req: u64) -> Option<Result<Reply, HostError>> {
    match h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Reply { req: r, .. } if r.0 == req),
    ) {
        Some(ToHost::Reply { result, .. }) => Some(result),
        _ => None,
    }
}

fn open_water() -> Arc<dyn dhruva_engine::plugins::chart_query::ChartData> {
    synth::Synth::new(vec![synth::water_cell(
        "SUP1",
        22_000,
        (50.0, 5.0, 50.2, 5.4),
        20.0,
        vec![],
    )])
    .arc()
}

/// The service is used through the supervisor: a plugin without the
/// permission is refused and nothing runs, one with it gets one answer for
/// each segment, and the sizes of the rule are held at the door.
#[test]
fn chart_query_through_the_supervisor_needs_its_permission() {
    let r = Rig::with_charts(
        vec![plug(A, &[]), plug(B, &[Permission::ChartQuery])],
        open_water(),
        None,
    );
    let h = r.up(&[A, B]);
    h.send(&chart_request(A, 1, 2, 0.1));
    assert_eq!(reply_to(&h, 1), Some(Err(HostError::NotAllowed)));
    h.send(&chart_request(B, 2, 3, 0.1));
    match reply_to(&h, 2) {
        Some(Ok(Reply::ChartResults(v))) => {
            assert_eq!(v.len(), 3);
            assert!(v.iter().all(|x| x.class == SegmentClass::Clear), "{v:?}");
        }
        other => panic!("{other:?}"),
    }
    // One too many is refused before any work.
    h.send(&chart_request(B, 3, MAX_CHECK_SEGMENTS + 1, 0.1));
    assert_eq!(reply_to(&h, 3), Some(Err(HostError::TooLarge)));
    // A mask over the cap likewise, and the safety depth is the app's.
    h.send(&FromHost::Request {
        plugin: PluginId(B.into()),
        req: ReqId(4),
        request: Request::ChartMask {
            area: MaskArea {
                south_deg: 0.0,
                west_deg: 0.0,
                north_deg: 20.0,
                east_deg: 20.002,
            },
            cell_deg: 0.01,
            options: ChartOptions {
                min_depth_m: 0.0,
                clearance_m: 0.0,
            },
        },
    });
    assert_eq!(reply_to(&h, 4), Some(Err(HostError::TooLarge)));
    h.send(&FromHost::Request {
        plugin: PluginId(B.into()),
        req: ReqId(5),
        request: Request::ChartSafetyDepth,
    });
    assert_eq!(reply_to(&h, 5), Some(Ok(Reply::ChartDepth(5.0))));
    assert_eq!(r.state(B), Some(PluginState::Running), "no strike");
}

/// A plugin floods `chart-query` with big calls on slow charts: the work is
/// on the chart worker, so the anchor watch goes on raising its alarm, the
/// supervisor still answers another plugin, the queue is short and the
/// excess is told `busy` at once.
#[test]
fn alarm_not_delayed_while_chart_query_floods() {
    let mut slow = synth::Synth::new(vec![synth::water_cell(
        "SLOW1",
        22_000,
        (50.0, 5.0, 50.2, 5.4),
        20.0,
        vec![],
    )]);
    slow.delay = Duration::from_millis(40);
    let r = Rig::with_charts(
        vec![
            plug(A, &[Permission::ChartQuery, Permission::Position]),
            plug(B, &[]),
        ],
        slow.arc(),
        // A long call time: the flood is held back by the queue, not by the
        // deadline.
        Some(dhruva_engine::plugins::chart_query::Limits {
            call_deadline: Duration::from_secs(30),
            budget_burst_ms: 1.0e9,
            budget_refill_ms_per_s: 1.0e9,
            ..Default::default()
        }),
    );
    r.arm_dragging_anchor();
    for _ in 0..5 {
        r.tick();
    }
    let h = r.up(&[A, B]);
    let before = *r.anchors.lock().unwrap();
    let mut req = 100;
    for round in 0..20 {
        for _ in 0..20 {
            req += 1;
            // A long leg: many tiles, each one slow to build.
            h.send(&chart_request(A, req, 50, 0.38));
        }
        r.tick();
        if round % 5 == 0 {
            r.engine.plugins_barrier();
        }
    }
    let (running, waiting) = r.engine.plugin_chart_counts(A);
    assert!(running <= 1, "running {running}");
    assert!(waiting <= 4, "waiting {waiting}");
    // Another plugin is still answered at once.
    h.send(&FromHost::Request {
        plugin: PluginId(B.into()),
        req: ReqId(5000),
        request: Request::FieldsList,
    });
    let ans = h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Reply { req, .. } if req.0 == 5000),
    );
    assert!(
        matches!(
            ans,
            Some(ToHost::Reply {
                result: Ok(Reply::Fields(_)),
                ..
            })
        ),
        "{ans:?}"
    );
    for _ in 0..5 {
        r.tick();
    }
    assert!(
        *r.anchors.lock().unwrap() >= before + 10,
        "anchor events kept coming: {}",
        r.anchors.lock().unwrap()
    );
    assert!(r.engine.anchor_state().is_alarm());
    let busy = h.count(|m| {
        matches!(
            m,
            ToHost::Reply {
                result: Err(HostError::Busy),
                ..
            }
        )
    });
    assert!(busy > 0, "the excess was refused");
    wait_until("the chart worker is idle", || {
        r.engine.plugin_chart_pool_idle()
    });
    assert!(r.engine.anchor_state().is_alarm());
}

/// The engine's own charts, not a test double: with no chart folder, the
/// built-in base map is all there is. A leg inland is `land` from the base
/// map only, a leg far out at sea is `unknown`, and a leg that ends near
/// the coast is `land` (the 2 nm berth). The first call builds tiles of
/// real coast, and says how long it took.
#[test]
fn chart_query_on_the_engines_own_base_map() {
    let r = Rig::new(vec![plug(A, &[Permission::ChartQuery])]);
    let h = r.up(&[A]);
    let leg = |req: u64, a: (f64, f64), b: (f64, f64)| FromHost::Request {
        plugin: PluginId(A.into()),
        req: ReqId(req),
        request: Request::ChartCheck {
            segments: vec![ChartSegment {
                from: LatLon {
                    lat_deg: a.0,
                    lon_deg: a.1,
                },
                to: LatLon {
                    lat_deg: b.0,
                    lon_deg: b.1,
                },
            }],
            options: ChartOptions {
                min_depth_m: 5.0,
                clearance_m: 0.0,
            },
        },
    };
    let one = |req: u64| match reply_to(&h, req) {
        Some(Ok(Reply::ChartResults(mut v))) => v.remove(0),
        other => panic!("{req}: {other:?}"),
    };
    let started = Instant::now();
    h.send(&leg(1, (48.0, 2.0), (48.05, 2.05)));
    let inland = one(1);
    eprintln!("inland leg took {:?}", started.elapsed());
    assert_eq!(inland.class, SegmentClass::Land, "{inland:?}");
    assert!(inland.base_map_only);
    h.send(&leg(2, (45.0, -30.0), (45.0, -29.9)));
    let sea = one(2);
    assert_eq!(sea.class, SegmentClass::Unknown, "{sea:?}");
    assert!(sea.base_map_only);
    // Brest, the Atlantic coast of France: a leg from open water to the
    // coast ends on land, found well before the leg's end.
    let started = Instant::now();
    h.send(&leg(3, (48.4, -5.5), (48.39, -4.5)));
    let coast = one(3);
    eprintln!("coastal leg took {:?}", started.elapsed());
    assert_eq!(coast.class, SegmentClass::Land, "{coast:?}");
    let first = coast.first_fail.expect("where it starts");
    assert!(first.lon_deg < -4.6, "{first:?}");
}

// ------------------------------------------------------------ AI apps

const AI: Uuid = Uuid::from_u128(1);

fn ai_tool(name: &str, is_job: bool) -> AssistTool {
    AssistTool {
        name: name.into(),
        description: "A tool.".into(),
        input_schema: r#"{"type":"object"}"#.into(),
        is_job,
        uses_network: false,
    }
}

impl Rig {
    /// The next host, with each plugin loaded that has tools for AI apps,
    /// but not the one named `loading`.
    fn up_ai(&self, ids: &[&str], loading: Option<&str>) -> FakeHost {
        let h = self.host();
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            if loading == Some(plugin.0.as_str()) {
                continue;
            }
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers(),
                compiled: None,
                tools: vec![ai_tool("quick", false), ai_tool("long", true)],
            });
        }
        for id in ids.iter().filter(|id| loading != Some(**id)) {
            self.wait_state(id, |s| *s == PluginState::Running);
        }
        self.engine.plugins_barrier();
        h
    }

    /// Starts `tool` and waits until the host has the call.
    fn ai_run(&self, h: &FakeHost, id: &str, tool: &str) -> (u64, CallId) {
        let run = self.engine.assist_start(AI, id, tool, "{}").unwrap();
        let sent = h.wait_for(WAIT, |m| {
            matches!(
                m,
                ToHost::Call {
                    call: Call::Assist { .. },
                    ..
                }
            )
        });
        let Some(ToHost::Call { id: call, .. }) = sent else {
            panic!("no call")
        };
        (run, call)
    }

    /// Plugin time passes a second at a time, so the heartbeat holds.
    fn seconds(&self, n: u64) {
        for _ in 0..n {
            self.advance(1);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn ai_running(&self, run: u64) -> bool {
        matches!(
            self.engine.assist_state(AI, run),
            AssistState::Running { .. }
        )
    }
}

#[test]
fn a_host_that_does_not_answer_a_quick_ai_call_is_stopped() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up_ai(&[A], None);
    // Answered in time: nothing happens later.
    let (run, call) = r.ai_run(&h, A, "quick");
    h.send(&FromHost::CallDone {
        id: call,
        result: Ok(CallOutput::Value(Value::Text("{}".into()))),
    });
    wait_until("the run is done", || !r.ai_running(run));
    r.seconds(12);
    assert_eq!(r.launcher.kills(), 0);

    let (run, _) = r.ai_run(&h, A, "quick");
    r.seconds(9);
    assert_eq!(r.launcher.kills(), 0);
    assert!(r.ai_running(run));
    r.seconds(1);
    wait_until("the host is stopped", || r.launcher.kills() == 1);
    wait_until("the run failed", || !r.ai_running(run));
    assert!(matches!(
        r.engine.assist_state(AI, run),
        AssistState::Failed(_)
    ));
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn a_host_that_does_not_answer_a_cancel_is_stopped() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up_ai(&[A], None);
    let (run, _) = r.ai_run(&h, A, "long");
    // A job may take its time.
    r.seconds(12);
    assert_eq!(r.launcher.kills(), 0);
    r.engine.assist_cancel(AI);
    h.wait_for(WAIT, |m| matches!(m, ToHost::Cancel { .. }))
        .expect("a cancel");
    r.seconds(9);
    assert_eq!(r.launcher.kills(), 0);
    r.seconds(1);
    wait_until("the host is stopped", || r.launcher.kills() == 1);
    assert_eq!(r.engine.assist_state(AI, run), AssistState::Gone);
    assert_eq!(r.strikes(A), 0);
}

#[test]
fn a_quick_ai_call_is_not_judged_while_the_host_loads_a_plugin() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up_ai(&[A, B], Some(B));
    let (run, _) = r.ai_run(&h, A, "quick");
    r.seconds(12);
    assert_eq!(r.launcher.kills(), 0);
    assert!(r.ai_running(run));
}

/// Five deaths in ten minutes, each while an AI's call was in flight and
/// another plugin was loading: neither the rule for deaths nobody is to
/// blame for nor the one for deaths during loading turns anything off.
#[test]
fn deaths_during_ai_calls_never_turn_the_persons_plugins_off() {
    let (c, d) = ("org.c", "org.d");
    let all = [A, B, c, d];
    let r = Rig::new(all.iter().map(|id| plug(id, &[])).collect());
    let wait = [2, 6, 31, 301, 301];
    let mut h = r.up_ai(&all, Some(B));
    for (n, id) in [A, A, c, c, d].into_iter().enumerate() {
        let (run, _) = r.ai_run(&h, id, "long");
        h.die();
        wait_until("the run failed", || !r.ai_running(run));
        r.advance(wait[n]);
        h = r.up_ai(&all, Some(B));
    }
    for id in [A, c, d] {
        assert_eq!(r.state(id), Some(PluginState::Running), "{id}");
        assert_eq!(r.strikes(id), 0, "{id}");
    }
    assert_eq!(r.state(B), Some(PluginState::Starting));
    for id in [A, c] {
        assert_eq!(
            r.engine.assist_start(AI, id, "long", "{}"),
            Err(AssistRefused::Blocked),
            "{id}"
        );
    }
    // Broke once: still open to AI apps.
    r.ai_run(&h, d, "long");
}
