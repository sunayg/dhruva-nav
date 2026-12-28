// SPDX-License-Identifier: GPL-3.0-or-later
//! Permissions and the basic host services (plan Task 10): log, settings,
//! navigation reads, routes, storage. Every request is answered by the
//! engine; a fake host plays the plugin host. The plugin clock is a test
//! clock, so rate and quota timers take no real time.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{FakeClock, fix_at};
use dhruva_core::LatLon as CoreLatLon;
use dhruva_engine::plugins::perms;
use dhruva_engine::plugins::services::validate_settings;
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{
    Engine, HostKind, InstallSource, InstalledPlugin, PluginStore, Route, SimConfig, Waypoint,
};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

/// A hang guard, not a timing check: generous so a slow, busy machine passes.
const WAIT: Duration = Duration::from_secs(60);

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

fn offers_with(wants: Vec<EventKind>, schema: Option<&str>) -> Offers {
    Offers {
        layers: vec![],
        panels: vec![],
        commands: vec![],
        settings_schema: schema.map(str::to_string),
        wants,
    }
}

fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

fn is_fix_call(m: &ToHost) -> bool {
    matches!(
        m,
        ToHost::Call {
            call: Call::Event(Event::Fix(_)),
            ..
        }
    )
}

struct Rig {
    dir: TempDir,
    clock: FakeClock,
    time: PluginTime,
    hosts: Receiver<FakeHost>,
    launcher: FakeLauncher,
    engine: Engine,
    next_req: Mutex<u64>,
}

impl Rig {
    fn new(plugins: Vec<InstalledPlugin>) -> Rig {
        Rig::prepared(plugins, |_| {})
    }

    /// `prepare` gets the engine's data folder before the engine starts.
    fn prepared(plugins: Vec<InstalledPlugin>, prepare: impl FnOnce(&std::path::Path)) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        {
            let store = PluginStore::open(&data).unwrap();
            for p in &plugins {
                store.upsert(p).unwrap();
            }
        }
        prepare(&data);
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
            dir,
            clock,
            time,
            hosts,
            launcher,
            engine,
            next_req: Mutex::new(1),
        }
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn host(&self) -> FakeHost {
        self.hosts.recv_timeout(WAIT).expect("a host was launched")
    }

    fn advance(&self, secs: u64) {
        self.time.advance(Duration::from_secs(secs));
        self.engine.plugins_barrier();
    }

    /// `advance`, but only once host `h` has answered every ping it was sent.
    /// The fake clock can run far ahead of the fake host's reader thread on a
    /// busy machine; without this the heartbeat (10 fake seconds) ends a
    /// healthy host and the test fails for the wrong reason. It waits for
    /// every ping the engine has sent, not only those the fake host has
    /// already read: a ping still on its way would otherwise be answered
    /// after the clock has moved on.
    fn advance_alive(&self, _h: &FakeHost, secs: u64) {
        let pings = self.engine.plugin_pings();
        // A host the engine has stopped answers nothing more: then there is
        // no heartbeat to keep.
        wait_until("the host answered its pings", || {
            self.engine.plugin_pongs() >= pings || self.launcher.kills() > 0
        });
        self.advance(secs);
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

    /// A host that has loaded each plugin, answering `Loaded` with `offers`.
    fn up_with(&self, ids: &[&str], offers: Offers) -> FakeHost {
        let h = self.host();
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: offers.clone(),
                compiled: None,
                tools: Vec::new(),
            });
        }
        for id in ids {
            self.wait_state(id, |s| *s == PluginState::Running);
        }
        h
    }

    fn up(&self, ids: &[&str]) -> FakeHost {
        self.up_with(ids, offers_with(vec![EventKind::Fix], None))
    }

    /// Send a request as `plugin` and wait for its answer.
    fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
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
        let Some(ToHost::Reply { result, .. }) = h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    fn fix_lat(&self, lat: f64) {
        self.engine
            .push_fix(fix_at(CoreLatLon { lat, lon: 73.8 }, &self.clock));
    }
}

fn start() -> CoreLatLon {
    CoreLatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

fn done(h: &FakeHost, id: CallId) {
    h.send(&FromHost::CallDone {
        id,
        result: Ok(CallOutput::Done),
    });
}

/// The next `Fix` call; the call is answered, so the next may follow.
fn next_fix(h: &FakeHost) -> FixData {
    let Some(ToHost::Call {
        id,
        call: Call::Event(Event::Fix(f)),
        ..
    }) = h.wait_for(WAIT, is_fix_call)
    else {
        panic!("no fix call")
    };
    done(h, id);
    f
}

// ---------------------------------------------------------------- permissions

#[test]
fn request_without_permission_is_refused_even_if_host_allows() {
    // The fake host sends everything; the engine decides.
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    assert_eq!(r.ask(&h, A, Request::ReadFix), Err(HostError::NotAllowed));
    assert_eq!(
        r.ask(&h, A, Request::ReadRoutes),
        Err(HostError::NotAllowed)
    );
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::ReadVariation(LatLon {
                lat_deg: 1.0,
                lon_deg: 1.0
            })
        ),
        Err(HostError::NotAllowed)
    );
    assert_eq!(
        r.ask(&h, A, Request::ReadActive { max_points: 10 }),
        Err(HostError::NotAllowed)
    );
}

#[test]
fn a_field_may_be_published_only_while_a_plugin_runs_and_all_are_on() {
    let none = Rig::new(vec![]);
    assert!(!none.engine.plugins_may_publish());
    let r = Rig::new(vec![plug(A, &[])]);
    let _h = r.up(&[A]);
    assert!(r.engine.plugins_may_publish());
    r.engine.plugins_set_master(false);
    assert!(!r.engine.plugins_may_publish());
}

#[test]
fn revoked_permission_refused() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    assert!(matches!(r.ask(&h, A, Request::ReadFix), Ok(Reply::Fix(_))));
    r.engine
        .plugin_revoke(A, Permission::Position, true)
        .unwrap();
    // No reload, no barrier: the very next request is refused.
    assert_eq!(r.ask(&h, A, Request::ReadFix), Err(HostError::NotAllowed));
    r.engine
        .plugin_revoke(A, Permission::Position, false)
        .unwrap();
    assert!(matches!(r.ask(&h, A, Request::ReadFix), Ok(Reply::Fix(_))));
}

#[test]
fn a_store_error_refuses_the_request() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    assert!(matches!(r.ask(&h, A, Request::ReadFix), Ok(Reply::Fix(_))));
    // Damage the stored row behind the engine's back: `granted` still says
    // position, `revoked` is unreadable. The supervisor's own copy still
    // says "allowed"; the store says "error".
    {
        let c = rusqlite::Connection::open(r.data().join("plugins.sqlite")).unwrap();
        c.execute("UPDATE plugins SET revoked = 'bogus' WHERE id = ?1", [A])
            .unwrap();
    }
    assert_eq!(r.ask(&h, A, Request::ReadFix), Err(HostError::NotAllowed));
    let store = PluginStore::open(&r.data()).unwrap();
    assert!(!perms::allowed(&store, A, Permission::Position));
    assert!(!perms::allowed(&store, "org.missing", Permission::Position));
}

#[test]
fn perms_allowed_is_granted_and_not_revoked() {
    let dir = TempDir::new().unwrap();
    let store = PluginStore::open(dir.path()).unwrap();
    let mut p = plug(A, &[Permission::Position, Permission::Network]);
    p.revoked = vec![Permission::Network];
    store.upsert(&p).unwrap();
    assert!(perms::allowed(&store, A, Permission::Position));
    assert!(!perms::allowed(&store, A, Permission::Network));
    assert!(!perms::allowed(&store, A, Permission::Files));
}

#[test]
fn fields_answer_and_chart_query_needs_its_permission() {
    let r = Rig::new(vec![
        plug(A, &[]),
        plug(B, &[Permission::FieldsRead, Permission::ChartQuery]),
    ]);
    let h = r.up(&[A, B]);
    // `fields` is built: a plugin lists its own fields with no permission
    // at all, and one with `fields-read` also asks for those of others.
    assert!(matches!(
        r.ask(&h, A, Request::FieldsList),
        Ok(Reply::Fields(v)) if v.is_empty()
    ));
    assert!(matches!(
        r.ask(&h, B, Request::FieldsList),
        Ok(Reply::Fields(v)) if v.is_empty()
    ));
    // A field that is not there is `invalid-input`, whatever the permission.
    assert!(matches!(
        r.ask(&h, B, Request::FieldRemove("fld-0".into())),
        Err(HostError::InvalidInput(_))
    ));
    // `chart-query` needs `chart-query`. Not granted: refused, whatever the
    // host says.
    assert_eq!(
        r.ask(&h, A, Request::ChartSafetyDepth),
        Err(HostError::NotAllowed)
    );
    // Granted: the service answers (the rig's charts are empty: the safety
    // depth is the default).
    assert!(matches!(
        r.ask(&h, B, Request::ChartSafetyDepth),
        Ok(Reply::ChartDepth(d)) if d > 0.0
    ));
    // Each service needs its own permission: taking `fields-read` back does
    // not touch `chart-query`, and the plugin's own fields still list.
    r.engine
        .plugin_revoke(B, Permission::FieldsRead, true)
        .unwrap();
    assert!(matches!(
        r.ask(&h, B, Request::FieldsList),
        Ok(Reply::Fields(_))
    ));
    assert!(matches!(
        r.ask(&h, B, Request::ChartSafetyDepth),
        Ok(Reply::ChartDepth(_))
    ));
    r.engine
        .plugin_revoke(B, Permission::ChartQuery, true)
        .unwrap();
    assert_eq!(
        r.ask(&h, B, Request::ChartSafetyDepth),
        Err(HostError::NotAllowed)
    );
    assert_eq!(state_of(&r, B), Some(PluginState::Running), "no strike");
}

fn state_of(r: &Rig, id: &str) -> Option<PluginState> {
    r.state(id)
}

#[test]
fn chart_time_wanted_but_never_sent() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up_with(
        &[A],
        offers_with(
            vec![
                EventKind::Fix,
                EventKind::ChartTime,
                EventKind::FieldsChanged,
            ],
            None,
        ),
    );
    r.fix_lat(15.0);
    next_fix(&h);
    r.engine.plugins_barrier();
    // Wanting them is fine: the plugin runs and gets its fixes. The engine
    // has no chart time or field changes to send in stage 4, so every event
    // the plugin has been sent is a fix.
    assert_eq!(r.state(A), Some(PluginState::Running));
    let events = |h: &FakeHost| {
        h.count(|m| {
            matches!(
                m,
                ToHost::Call {
                    call: Call::Event(_),
                    ..
                }
            )
        })
    };
    assert!(events(&h) >= 1, "the fix event was sent");
    assert_eq!(
        events(&h),
        h.count(is_fix_call),
        "every event sent is a fix event"
    );
    r.fix_lat(15.2);
    r.advance(2);
    next_fix(&h);
    r.engine.plugins_barrier();
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(
        events(&h),
        h.count(is_fix_call),
        "still only fix events after more time"
    );
}

// ---------------------------------------------------------------- fix events

#[test]
fn fix_events_coalesced_to_one_per_second() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    r.fix_lat(15.0);
    let first = next_fix(&h);
    assert!((first.at.lat_deg - 15.0).abs() < 1e-9);
    for i in 1..=5 {
        r.fix_lat(15.0 + f64::from(i) * 0.001);
    }
    wait_until("six fixes published", || {
        r.engine.plugin_snapshot_generation() >= 6
    });
    r.engine.plugins_barrier();
    // Less than a second since the first: nothing yet.
    assert_eq!(h.count(is_fix_call), 1);
    r.advance(1);
    let second = next_fix(&h);
    assert!(
        (second.at.lat_deg - 15.005).abs() < 1e-9,
        "the latest fix, not an old one: {second:?}"
    );
    r.engine.plugins_barrier();
    assert_eq!(h.count(is_fix_call), 2);
    // Nothing new, so nothing more, however long it waits.
    r.advance(5);
    assert_eq!(h.count(is_fix_call), 2);
}

#[test]
fn simulated_fix_is_marked() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    r.fix_lat(15.0);
    assert!(!next_fix(&h).simulated);
    r.engine.set_simulator(Some(SimConfig {
        start: start(),
        sog_kn: 3.0,
        cog_deg: 90.0,
    }));
    r.clock.advance(2);
    r.engine.tick();
    r.advance(2);
    let f = next_fix(&h);
    assert!(f.simulated, "{f:?}");
}

#[test]
fn only_plugins_with_position_get_fix_events() {
    let r = Rig::new(vec![plug(A, &[Permission::Position]), plug(B, &[])]);
    let h = r.up(&[A, B]);
    r.fix_lat(15.0);
    let Some(ToHost::Call { plugin, .. }) = h.wait_for(WAIT, is_fix_call) else {
        panic!()
    };
    assert_eq!(plugin.0, A);
    r.advance(2);
    assert_eq!(
        h.count(|m| matches!(m, ToHost::Call { plugin, call: Call::Event(Event::Fix(_)), .. } if plugin.0 == B)),
        0
    );
}

#[test]
fn a_fix_event_is_not_sent_after_the_permission_is_revoked() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    r.engine
        .plugin_revoke(A, Permission::Position, true)
        .unwrap();
    r.engine.plugins_barrier();
    r.fix_lat(15.0);
    wait_until("published", || r.engine.plugin_snapshot_generation() >= 1);
    r.advance(2);
    assert_eq!(h.count(is_fix_call), 0);
}

// ---------------------------------------------------------------- settings

const SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "ring_step_nm": {"type":"number","title":"Ring step","minimum":0.1,"maximum":10,
                     "default":1,"x-unit":"nm"},
    "count": {"type":"integer","minimum":1,"maximum":5,"multipleOf":1,"default":3},
    "mode": {"type":"string","enum":["a","b"],"default":"a"},
    "on": {"type":"boolean","default":true},
    "names": {"type":"array","items":{"type":"string"}}
  }
}"#;

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn settings_validation_rejects_out_of_range_and_unknown_fields() {
    let ok = validate_settings(SCHEMA, r#"{"ring_step_nm": 2}"#).unwrap();
    let v = json(&ok);
    assert_eq!(v["ring_step_nm"], 2);
    // Defaults fill what is missing.
    assert_eq!(v["count"], 3);
    assert_eq!(v["mode"], "a");
    assert_eq!(v["on"], true);

    for bad in [
        r#"{"ring_step_nm": 11}"#,
        r#"{"ring_step_nm": 0.05}"#,
        r#"{"ring_step_nm": "2"}"#,
        r#"{"count": 1.5}"#,
        r#"{"count": 6}"#,
        r#"{"mode": "c"}"#,
        r#"{"on": 1}"#,
        r#"{"names": [1]}"#,
        r#"{"names": "x"}"#,
        r#"{"nope": 1}"#,
        r#"[1]"#,
        r#"nonsense"#,
        // Too deep.
        r#"{"names": [[[[[[[[[["x"]]]]]]]]]]}"#,
    ] {
        assert!(validate_settings(SCHEMA, bad).is_err(), "accepted {bad}");
    }
    // A value document over 64 KiB.
    let big = format!(r#"{{"names": ["{}"]}}"#, "x".repeat(70_000));
    assert!(validate_settings(SCHEMA, &big).is_err());
    // multipleOf.
    let schema = r#"{"type":"object","properties":{"s":{"type":"number","multipleOf":0.5}}}"#;
    assert!(validate_settings(schema, r#"{"s": 1.5}"#).is_ok());
    assert!(validate_settings(schema, r#"{"s": 1.4}"#).is_err());
}

#[test]
fn settings_schema_over_64k_refused() {
    let pad = "x".repeat(66 * 1024);
    let schema = format!(
        r#"{{"type":"object","properties":{{"a":{{"type":"string","description":"{pad}"}}}}}}"#
    );
    assert!(schema.len() > 64 * 1024);
    assert!(validate_settings(&schema, "{}").is_err());
}

#[test]
fn a_bad_schema_is_refused() {
    for schema in [
        // Unknown keyword.
        r#"{"type":"object","properties":{"a":{"type":"string","pattern":".*"}}}"#,
        // Unknown unit.
        r#"{"type":"object","properties":{"a":{"type":"number","x-unit":"furlong"}}}"#,
        // Default out of range.
        r#"{"type":"object","properties":{"a":{"type":"number","maximum":1,"default":5}}}"#,
        // Not an object schema.
        r#"{"type":"string"}"#,
        r#"[]"#,
        // Minimum above maximum.
        r#"{"type":"object","properties":{"a":{"type":"number","minimum":3,"maximum":1}}}"#,
        // multipleOf of zero.
        r#"{"type":"object","properties":{"a":{"type":"number","multipleOf":0}}}"#,
    ] {
        assert!(
            validate_settings(schema, "{}").is_err(),
            "accepted {schema}"
        );
    }
    // More than 200 fields.
    let mut props = String::new();
    for i in 0..201 {
        if i > 0 {
            props.push(',');
        }
        props.push_str(&format!(r#""f{i}":{{"type":"boolean"}}"#));
    }
    let many = format!(r#"{{"type":"object","properties":{{{props}}}}}"#);
    assert!(validate_settings(&many, "{}").is_err());
}

#[test]
fn the_engine_validates_settings_against_the_plugins_schema() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up_with(&[A], offers_with(vec![], Some(SCHEMA)));
    assert!(
        r.engine
            .plugin_set_settings(A, r#"{"ring_step_nm": 99}"#)
            .is_err()
    );
    assert!(r.engine.plugin_set_settings(A, r#"{"nope": 1}"#).is_err());
    r.engine
        .plugin_set_settings(A, r#"{"ring_step_nm": 2}"#)
        .unwrap();
    let stored = PluginStore::open(&r.data()).unwrap().settings(A).unwrap();
    let v = json(&stored);
    assert_eq!(v["ring_step_nm"], 2);
    assert_eq!(v["mode"], "a", "the normalised document is what is stored");
    let Some(ToHost::Call {
        call: Call::Event(Event::SettingsChanged { settings_json }),
        ..
    }) = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Event(Event::SettingsChanged { .. }),
                ..
            }
        )
    })
    else {
        panic!("no settings event")
    };
    assert_eq!(json(&settings_json), v);
}

#[test]
fn a_schema_that_does_not_parse_stops_the_plugin() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    h.wait_for(WAIT, is_load).expect("load");
    h.send(&FromHost::Loaded {
        plugin: PluginId(A.into()),
        offers: offers_with(
            vec![],
            Some(r#"{"type":"object","properties":{"a":{"type":"string","pattern":"x"}}}"#),
        ),
        compiled: None,
        tools: Vec::new(),
    });
    r.wait_state(A, |s| matches!(s, PluginState::Stopped { .. }));
}

// ---------------------------------------------------------------- log

fn sink(r: &Rig) -> Arc<Mutex<Vec<String>>> {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let l2 = lines.clone();
    r.engine.plugin_set_log_sink(Arc::new(move |s: &str| {
        l2.lock().unwrap().push(s.to_string())
    }));
    lines
}

fn log(text: &str) -> Request {
    Request::Log(LogLine {
        level: LogLevel::Info,
        text: text.to_string(),
    })
}

#[test]
fn log_rate_limited() {
    let r = Rig::new(vec![plug(A, &[])]);
    let lines = sink(&r);
    let h = r.up(&[A]);
    for i in 0..150u64 {
        h.send(&FromHost::Request {
            plugin: PluginId(A.into()),
            req: ReqId(1000 + i),
            request: log(&format!("hello {i}")),
        });
    }
    wait_until("150 replies", || {
        h.count(|m| matches!(m, ToHost::Reply { req, .. } if req.0 >= 1000)) == 150
    });
    // Dropped lines are answered like the others, without an error.
    assert!(
        h.all()
            .iter()
            .all(|m| !matches!(m, ToHost::Reply { result: Err(_), .. })),
        "a dropped log line is not an error"
    );
    let hello = |l: &String| l.contains("hello ");
    assert_eq!(
        lines.lock().unwrap().iter().filter(|l| hello(l)).count(),
        100
    );
    // The next second: one summary line says how many were dropped, then
    // the new line.
    r.advance(1);
    assert_eq!(
        r.ask(&h, A, log("after")),
        Ok(Reply::Done),
        "the plugin may log again"
    );
    let all = lines.lock().unwrap().clone();
    let summaries: Vec<&String> = all.iter().filter(|l| l.contains("dropped")).collect();
    assert_eq!(summaries.len(), 1, "{all:?}");
    assert!(summaries[0].contains("50"), "{}", summaries[0]);
    assert!(summaries[0].contains(A));
    assert!(all.iter().any(|l| l.contains("after")));
}

#[test]
fn log_lines_are_clipped_and_cleaned() {
    let r = Rig::new(vec![plug(A, &[])]);
    let lines = sink(&r);
    let h = r.up(&[A]);
    // A forged line: a newline, then a line that looks like another
    // plugin's; a right-to-left override; a NUL; a carriage return.
    assert_eq!(
        r.ask(
            &h,
            A,
            log("one\nnext\r\u{202E}evil\u{0}\u{200B}\ndhruva: plugin org.other: [Error] boom")
        ),
        Ok(Reply::Done)
    );
    // Long text, in 4-byte characters, is cut on a character boundary.
    assert_eq!(r.ask(&h, A, log(&"\u{1F600}".repeat(900))), Ok(Reply::Done));
    assert_eq!(r.ask(&h, A, log(&"x".repeat(5000))), Ok(Reply::Done));
    let all = lines.lock().unwrap().clone();
    assert_eq!(all.len(), 3, "{all:?}");
    for l in &all {
        assert!(!l.contains('\n') && !l.contains('\r'), "{l:?}");
        assert!(!l.contains('\u{202E}') && !l.contains('\u{200B}') && !l.contains('\0'));
        assert!(l.contains(A));
        assert!(l.len() <= 1024 + 100, "{} bytes", l.len());
    }
    assert!(all[0].contains("one next"));
    assert!(
        !all[0].starts_with("dhruva: plugin org.other"),
        "the forged text stays inside the plugin's own line"
    );
    assert!(all[1].len() > 900, "some of the emoji are kept");
    let text_len = |l: &String| l.len() - l.find(']').unwrap();
    assert!(text_len(&all[1]) <= 1024 + 2);
    assert!(text_len(&all[2]) <= 1024 + 2);
}

// ---------------------------------------------------------------- navigation

fn wp(name: &str, lat: f64, lon: f64) -> Waypoint {
    Waypoint {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        pos: CoreLatLon { lat, lon },
        sym: None,
        note: None,
        created: None,
        eta: None,
    }
}

fn nav_perms() -> Vec<Permission> {
    vec![Permission::Position, Permission::RoutesRead]
}

#[test]
fn marks_are_read_from_the_real_engine_and_clamped() {
    let r = Rig::new(vec![plug(A, &nav_perms())]);
    for i in 0..350 {
        let m = wp(&format!("m{i}"), 15.0 + f64::from(i) * 0.0001, 73.8);
        r.engine.save_waypoint(&m).unwrap();
    }
    let far = wp("far", 40.0, 10.0);
    r.engine.save_waypoint(&far).unwrap();
    let h = r.up(&[A]);
    let Ok(Reply::Marks(m)) = r.ask(
        &h,
        A,
        Request::ReadMarksInBox {
            south_deg: 14.0,
            west_deg: 73.0,
            north_deg: 16.0,
            east_deg: 74.0,
            max: u16::MAX,
        },
    ) else {
        panic!("no marks")
    };
    assert_eq!(m.len(), 300, "clamped to 300");
    assert!(m.iter().all(|x| x.name != "far"));
    // Nearest the box centre (15.0, 73.5) first: m0 is the nearest.
    assert_eq!(m[0].name, "m0");
    let Ok(Reply::Mark(Some(one))) = r.ask(&h, A, Request::ReadMark(far.id.to_string())) else {
        panic!("no mark")
    };
    assert_eq!(one.name, "far");
    assert_eq!(one.id, far.id.to_string());
    assert!((one.at.lat_deg - 40.0).abs() < 1e-9);
    assert_eq!(
        r.ask(&h, A, Request::ReadMark(uuid::Uuid::new_v4().to_string())),
        Ok(Reply::Mark(None))
    );
    assert!(matches!(
        r.ask(&h, A, Request::ReadMark("not an id".into())),
        Err(HostError::InvalidInput(_))
    ));
}

#[test]
fn routes_are_read_from_the_real_engine() {
    let r = Rig::new(vec![plug(A, &nav_perms())]);
    let route = Route {
        id: uuid::Uuid::new_v4(),
        name: "Out".into(),
        points: vec![
            wp("w1", 15.0, 73.0),
            wp("w2", 15.5, 73.5),
            wp("w3", 16.0, 74.0),
        ],
    };
    r.engine.save_route(&route).unwrap();
    let h = r.up(&[A]);
    let Ok(Reply::Routes(list)) = r.ask(&h, A, Request::ReadRoutes) else {
        panic!()
    };
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Out");
    assert_eq!(list[0].id, route.id.to_string());
    assert!(list[0].length_nm > 60.0);
    let Ok(Reply::Route(Some(d))) = r.ask(&h, A, Request::ReadRoute(route.id.to_string())) else {
        panic!()
    };
    assert_eq!(d.name, "Out");
    assert_eq!(d.points.len(), 3);
    assert_eq!(
        r.ask(&h, A, Request::ReadRoute(uuid::Uuid::new_v4().to_string())),
        Ok(Reply::Route(None))
    );
}

#[test]
fn tracks_are_paged_and_thinned() {
    let r = Rig::new(vec![plug(A, &nav_perms())]);
    let id = r.engine.start_track("Day 1").unwrap();
    for i in 0..40 {
        r.clock.advance(30);
        r.fix_lat(15.0 + f64::from(i) * 0.002);
    }
    r.engine.stop_track().unwrap();
    let h = r.up(&[A]);
    let Ok(Reply::Tracks { items, total }) = r.ask(
        &h,
        A,
        Request::ReadTracks {
            page: 0,
            page_size: 10,
        },
    ) else {
        panic!()
    };
    assert_eq!(total, 1);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, id.to_string());
    assert_eq!(items[0].name, "Day 1");
    let n = items[0].points;
    assert!(n >= 20, "the recorder kept {n} points");
    // A page past the end is empty, not an error.
    let Ok(Reply::Tracks { items, total }) = r.ask(
        &h,
        A,
        Request::ReadTracks {
            page: 5,
            page_size: 10,
        },
    ) else {
        panic!()
    };
    assert!(items.is_empty());
    assert_eq!(total, 1);
    // A whole track, then thinned to 5 with both ends kept.
    let Ok(Reply::Track(all)) = r.ask(
        &h,
        A,
        Request::ReadTrack {
            id: id.to_string(),
            from_utc_ms: None,
            to_utc_ms: None,
            max_points: 100_000,
        },
    ) else {
        panic!()
    };
    assert_eq!(all.points.len() as u32, n);
    let Ok(Reply::Track(few)) = r.ask(
        &h,
        A,
        Request::ReadTrack {
            id: id.to_string(),
            from_utc_ms: None,
            to_utc_ms: None,
            max_points: 5,
        },
    ) else {
        panic!()
    };
    assert!(
        few.points.len() <= 5 && few.points.len() >= 2,
        "{}",
        few.points.len()
    );
    assert_eq!(few.points.first(), all.points.first());
    assert_eq!(few.points.last(), all.points.last());
    // A time window.
    let mid = all.points[all.points.len() / 2].0;
    let Ok(Reply::Track(late)) = r.ask(
        &h,
        A,
        Request::ReadTrack {
            id: id.to_string(),
            from_utc_ms: Some(mid),
            to_utc_ms: None,
            max_points: 100_000,
        },
    ) else {
        panic!()
    };
    assert!(late.points.len() < all.points.len());
    assert!(late.points.iter().all(|p| p.0 >= mid));
    assert!(matches!(
        r.ask(
            &h,
            A,
            Request::ReadTrack {
                id: "nope".into(),
                from_utc_ms: None,
                to_utc_ms: None,
                max_points: 5
            }
        ),
        Err(HostError::InvalidInput(_))
    ));
}

#[test]
fn the_active_route_and_follow_status_are_read_without_the_core_lock() {
    let r = Rig::new(vec![plug(A, &nav_perms())]);
    let route = Route {
        id: uuid::Uuid::new_v4(),
        name: "Out".into(),
        points: vec![
            wp("w1", 15.0, 73.8),
            wp("w2", 15.5, 73.8),
            wp("w3", 16.0, 73.8),
        ],
    };
    r.engine.save_route(&route).unwrap();
    let h = r.up(&[A]);
    let Ok(Reply::Active {
        route: none,
        points,
        follow,
    }) = r.ask(&h, A, Request::ReadActive { max_points: 100 })
    else {
        panic!()
    };
    assert!(none.is_none() && points.is_empty() && follow.is_none());

    r.engine.activate_route(route.id).unwrap();
    r.fix_lat(15.1);
    let got = std::cell::RefCell::new(None);
    wait_until("follow status", || {
        let Ok(Reply::Active {
            route,
            points,
            follow,
        }) = r.ask(&h, A, Request::ReadActive { max_points: 100 })
        else {
            return false;
        };
        if follow.is_some() {
            *got.borrow_mut() = Some((route, points, follow));
            true
        } else {
            false
        }
    });
    let (route_info, points, follow) = got.take().unwrap();
    let info = route_info.unwrap();
    assert_eq!(info.id, route.id.to_string());
    assert_eq!(info.name, "Out");
    assert_eq!(info.legs, 2);
    assert!(info.length_nm > 59.0);
    assert_eq!(points.len(), 3);
    let f = follow.unwrap();
    assert_eq!(f.to_wp, "w1", "the first fix heads for the first point");
    assert!(f.dist_nm > 5.0 && f.dist_nm < 7.0, "{f:?}");

    // Thinned to 2 points: the ends.
    let Ok(Reply::Active { points: two, .. }) = r.ask(&h, A, Request::ReadActive { max_points: 2 })
    else {
        panic!()
    };
    assert_eq!(two.len(), 2);
    assert_eq!(two[0], points[0]);
    assert_eq!(two[1], points[2]);

    r.engine.deactivate_route();
    wait_until("route off", || {
        matches!(
            r.ask(&h, A, Request::ReadActive { max_points: 10 }),
            Ok(Reply::Active {
                route: None,
                follow: None,
                ..
            })
        )
    });
}

#[test]
fn variation_is_read_from_the_engine() {
    let r = Rig::new(vec![plug(A, &nav_perms())]);
    r.engine
        .set_variation_source(dhruva_engine::VariationSource::Manual { var_deg: -2.5 })
        .unwrap();
    let h = r.up(&[A]);
    let Ok(Reply::Variation { deg_east }) = r.ask(
        &h,
        A,
        Request::ReadVariation(LatLon {
            lat_deg: 15.0,
            lon_deg: 73.0,
        }),
    ) else {
        panic!()
    };
    assert!((deg_east + 2.5).abs() < 1e-9, "{deg_east}");
}

#[test]
fn a_stored_manual_variation_is_what_plugins_read_after_a_restart() {
    // The person set Manual -2.5 in an earlier run; this run starts with it
    // already stored. Plugins must read the same value the app shows, not the
    // model's, until the setting is changed again.
    let r = Rig::prepared(vec![plug(A, &nav_perms())], |data| {
        let store = dhruva_engine::Store::open(&data.join("dhruva.sqlite")).unwrap();
        let json = serde_json::to_string(&dhruva_engine::VariationSource::Manual { var_deg: -2.5 })
            .unwrap();
        store.set_setting("variation", &json).unwrap();
    });
    assert_eq!(
        r.engine.variation_source(),
        dhruva_engine::VariationSource::Manual { var_deg: -2.5 },
        "the app side reads it back"
    );
    let h = r.up(&[A]);
    let Ok(Reply::Variation { deg_east }) = r.ask(
        &h,
        A,
        Request::ReadVariation(LatLon {
            lat_deg: 15.0,
            lon_deg: 73.0,
        }),
    ) else {
        panic!()
    };
    assert!((deg_east + 2.5).abs() < 1e-9, "{deg_east}");
}

#[test]
fn nav_reads_need_routes_read_and_position() {
    let r = Rig::new(vec![plug(A, &[Permission::Position])]);
    let h = r.up(&[A]);
    assert_eq!(
        r.ask(&h, A, Request::ReadRoutes),
        Err(HostError::NotAllowed)
    );
    assert_eq!(
        r.ask(&h, A, Request::ReadMark(uuid::Uuid::new_v4().to_string())),
        Err(HostError::NotAllowed)
    );
    let r2 = Rig::new(vec![plug(B, &[Permission::RoutesRead])]);
    let h2 = r2.up(&[B]);
    assert!(matches!(
        r2.ask(
            &h2,
            B,
            Request::ReadVariation(LatLon {
                lat_deg: 1.0,
                lon_deg: 1.0
            })
        ),
        Err(HostError::NotAllowed)
    ));
}

#[test]
fn route_events_go_only_to_plugins_that_may_read_routes() {
    let r = Rig::new(vec![
        plug(A, &nav_perms()),
        plug(B, &[Permission::Position]),
    ]);
    let route = Route {
        id: uuid::Uuid::new_v4(),
        name: "Out".into(),
        points: vec![wp("w1", 15.0, 73.8), wp("w2", 15.5, 73.8)],
    };
    r.engine.save_route(&route).unwrap();
    let h = r.up_with(
        &[A, B],
        offers_with(vec![EventKind::ActiveRoute, EventKind::Follow], None),
    );
    r.engine.activate_route(route.id).unwrap();
    r.fix_lat(15.1);
    let want = route.id.to_string();
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, |m| {
        matches!(m, ToHost::Call { plugin, call: Call::Event(Event::ActiveRoute(Some(i))), .. }
            if plugin.0 == A && *i == want)
    }) else {
        panic!("no active route event")
    };
    done(&h, id);
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, |m| {
        matches!(m, ToHost::Call { plugin, call: Call::Event(Event::Follow(FollowState::Following)), .. }
            if plugin.0 == A)
    }) else {
        panic!("no follow event")
    };
    done(&h, id);
    r.engine.plugins_barrier();
    assert_eq!(
        h.count(|m| matches!(m, ToHost::Call { plugin, call: Call::Event(Event::ActiveRoute(_) | Event::Follow(_)), .. } if plugin.0 == B)),
        0
    );
}

// ---------------------------------------------------------------- storage

fn write_op(name: &str, data: &[u8]) -> Request {
    Request::Storage(StorageOp::Write {
        name: name.into(),
        offset: 0,
        data: data.to_vec(),
    })
}

fn read_op(name: &str, len: u32) -> Request {
    Request::Storage(StorageOp::Read {
        name: name.into(),
        offset: 0,
        len,
    })
}

#[test]
fn the_data_folder_is_open_before_load_and_no_handle_is_sent() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    let Some(ToHost::Load { limits, .. }) = h.wait_for(WAIT, is_load) else {
        panic!()
    };
    assert_eq!(limits.storage_bytes, 64 << 20);
    let folder = r.data().join("plugins").join(A).join("data");
    assert!(folder.is_dir(), "{folder:?}: made before the plugin runs");
}

#[test]
fn the_load_carries_the_quota_and_the_folders_bytes_are_counted() {
    let mut p = plug(A, &[]);
    p.storage_bytes = 8 * 1024 * 1024;
    let r = Rig::prepared(vec![p], |data| {
        let folder = data.join("plugins").join(A).join("data");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("old.bin"), vec![1u8; 3000]).unwrap();
    });
    let h = r.host();
    let Some(ToHost::Load { limits, .. }) = h.wait_for(WAIT, is_load) else {
        panic!()
    };
    assert_eq!(limits.storage_bytes, 8 * 1024 * 1024);
    // What the folder holds counts (bytes and 4 KiB per file): a write that
    // takes the count past the quota is refused, one under it is not.
    let h = {
        h.send(&FromHost::Loaded {
            plugin: PluginId(A.into()),
            offers: offers_with(vec![], None),
            compiled: None,
            tools: Vec::new(),
        });
        r.wait_state(A, |s| *s == PluginState::Running);
        h
    };
    assert_eq!(
        r.ask(&h, A, write_op("ok.bin", &vec![0; 1000])),
        Ok(Reply::Done)
    );
    // A write is at most one part (1 MiB). The room left for fill.bin's data:
    // 8 MiB less old.bin (3000 B + 4 KiB), ok.bin (1000 B + 4 KiB) and
    // fill.bin's own 4 KiB = 8,372,320 B: seven whole parts and 1,032,288 B.
    // The odd 7,096 B only come out right if old.bin is counted.
    let part = vec![0u8; MAX_FILE_PART_BYTES];
    let fill = |offset: u64, data: Vec<u8>| {
        r.ask(
            &h,
            A,
            Request::Storage(StorageOp::Write {
                name: "fill.bin".into(),
                offset,
                data,
            }),
        )
    };
    for i in 0..7u64 {
        assert_eq!(fill(i * part.len() as u64, part.clone()), Ok(Reply::Done));
    }
    let seven = 7 * part.len() as u64;
    let left = 1_032_288usize;
    assert_eq!(
        fill(seven, vec![0; left]),
        Ok(Reply::Done),
        "exactly what is left"
    );
    assert_eq!(
        fill(seven + left as u64, vec![0]),
        Err(HostError::Unavailable("no room".into())),
        "one byte more is 'no room'"
    );
}

#[test]
fn a_plugin_with_a_quota_of_zero_gets_no_folder_and_no_storage() {
    let mut p = plug(A, &[]);
    p.storage_bytes = 0;
    let r = Rig::new(vec![p]);
    let h = r.up(&[A]);
    let folder = r.data().join("plugins").join(A).join("data");
    assert!(!folder.exists(), "no folder is made: {folder:?}");
    assert_eq!(
        r.ask(&h, A, write_op("a.bin", b"x")),
        Err(HostError::NotAllowed)
    );
    assert_eq!(
        r.ask(&h, A, Request::Storage(StorageOp::List)),
        Err(HostError::NotAllowed)
    );
    assert!(!folder.exists(), "still none: {folder:?}");
}

#[test]
fn storage_calls_are_not_held_to_the_100_calls_a_second_limit() {
    let r = Rig::new(vec![plug(A, &[Permission::Notices])]);
    let h = r.up(&[A]);
    assert_eq!(r.ask(&h, A, write_op("a.bin", b"hello")), Ok(Reply::Done));
    // 300 reads in a row, far over 100 in a second: none is rate limited
    // (the file pool bounds them: past its queue the answer is `Busy`).
    let mut outcomes = std::collections::BTreeMap::<String, u32>::new();
    for _ in 0..300 {
        let res = r.ask(&h, A, read_op("a.bin", 100));
        *outcomes.entry(format!("{res:?}")).or_default() += 1;
    }
    assert_eq!(
        outcomes.get(&format!(
            "{:?}",
            Ok::<_, HostError>(Reply::Bytes(b"hello".to_vec()))
        )),
        Some(&300),
        "{outcomes:?}"
    );
    assert!(
        !outcomes.keys().any(|k| k.contains("RateLimited")),
        "{outcomes:?}"
    );
    // Other calls are still limited, and the reads did not use up their 100.
    let (mut ok, mut limited) = (0, 0);
    for i in 0..150 {
        let res = r.ask(
            &h,
            A,
            Request::Notice(Notice {
                title: format!("Notice {i}"),
                text: "x".into(),
                level: Level::Info,
                sound: false,
            }),
        );
        match res {
            Ok(Reply::Done) => ok += 1,
            Err(HostError::RateLimited) => limited += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((ok, limited), (100, 50));
}

#[test]
fn storage_goes_through_the_engine_by_name() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    assert_eq!(r.ask(&h, A, write_op("a.bin", b"hello")), Ok(Reply::Done));
    let folder = r.data().join("plugins").join(A).join("data");
    assert_eq!(std::fs::read(folder.join("a.bin")).unwrap(), b"hello");
    assert_eq!(
        r.ask(&h, A, read_op("a.bin", 100)),
        Ok(Reply::Bytes(b"hello".to_vec()))
    );
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::Storage(StorageOp::Size {
                name: "a.bin".into()
            })
        ),
        Ok(Reply::Size(Some(5)))
    );
    let Ok(Reply::Stored(list)) = r.ask(&h, A, Request::Storage(StorageOp::List)) else {
        panic!()
    };
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "a.bin");
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::Storage(StorageOp::Rename {
                from: "a.bin".into(),
                to: "b.bin".into()
            })
        ),
        Ok(Reply::Done)
    );
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::Storage(StorageOp::Remove {
                name: "b.bin".into()
            })
        ),
        Ok(Reply::Done)
    );
    assert!(!folder.join("b.bin").exists());
}

#[test]
fn names_that_could_leave_the_folder_are_refused_and_nothing_is_made() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    let folder = r.data().join("plugins").join(A).join("data");
    let outside = r.data().join("plugins").join(A).join("escaped.bin");
    for bad in [
        "../escaped.bin",
        "/etc/x",
        "a/../../escaped.bin",
        "",
        ".",
        "..",
        "a\0b",
    ] {
        let name = bad.replace("\\0", "\0");
        let got = r.ask(&h, A, write_op(&name, b"x"));
        assert!(
            matches!(got, Err(HostError::InvalidInput(_))),
            "{bad:?} gave {got:?}"
        );
    }
    assert!(!outside.exists());
    // A link in the folder is never followed.
    std::os::unix::fs::symlink("/etc/hostname", folder.join("link.bin")).unwrap();
    let got = r.ask(&h, A, read_op("link.bin", 10));
    assert!(got.is_err(), "{got:?}");
}

#[test]
fn a_nearly_full_disk_stops_the_plugin_and_storage_writes_nothing_more() {
    let r = Rig::new(vec![plug(A, &[])]);
    let free = Arc::new(std::sync::atomic::AtomicU64::new(10_000 * MIB));
    {
        let f = free.clone();
        r.engine.plugin_set_free_space(Arc::new(move || {
            f.load(std::sync::atomic::Ordering::SeqCst)
        }));
    }
    let h = r.up(&[A]);
    assert_eq!(r.ask(&h, A, write_op("a.bin", b"x")), Ok(Reply::Done));
    // The disk runs low: the supervisor halts every plugin; a storage call
    // that still arrives is refused and writes nothing.
    free.store(100 * MIB, std::sync::atomic::Ordering::SeqCst);
    wait_until("stopped for the disk", || {
        r.advance_alive(&h, 1);
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let got = r.ask(&h, A, write_op("late.bin", b"x"));
    assert!(got.is_err(), "{got:?}");
    let folder = r.data().join("plugins").join(A).join("data");
    assert!(!folder.join("late.bin").exists());
}

#[test]
fn a_plugin_still_starting_is_measured_and_stopped_over_its_quota() {
    let mut p = plug(A, &[]);
    p.storage_bytes = 1000;
    let r = Rig::new(vec![p]);
    let h = r.host();
    // It has its Load but has not answered: still starting.
    let Some(ToHost::Load { .. }) = h.wait_for(WAIT, is_load) else {
        panic!()
    };
    assert_eq!(r.state(A), Some(PluginState::Starting));
    let folder = r.data().join("plugins").join(A).join("data");
    std::fs::write(folder.join("big.bin"), vec![7u8; 4096]).unwrap();
    wait_until("stopped for its storage while starting", || {
        r.advance(5);
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
}

// ------------------------------------------------- the entry cap

/// A data folder for `id` with `n` empty files, made before the engine starts.
fn with_files(n: usize) -> impl FnOnce(&std::path::Path) {
    move |data| {
        let folder = data.join("plugins").join(A).join("data");
        std::fs::create_dir_all(&folder).unwrap();
        for i in 0..n {
            std::fs::File::create(folder.join(format!("f{i}"))).unwrap();
        }
    }
}

fn no_room() -> HostError {
    HostError::Unavailable("no room".into())
}

/// `steps` plugin-clock steps of 2 s (one ping each), each waited out until
/// the host's pong is in: a healthy host that stays up while scans (every 5
/// s) run. (`Rig::advance_alive` is for a plugin that stops within a step.)
fn steady(r: &Rig, h: &FakeHost, steps: u32) {
    for _ in 0..steps {
        let k = h.count(|m| matches!(m, ToHost::Ping { .. })) + 1;
        r.advance(2);
        wait_until("the ping is answered", || {
            h.count(|m| matches!(m, ToHost::Ping { .. })) >= k
                && r.engine.plugin_pongs() >= k as u64
        });
    }
}

#[test]
fn a_write_that_would_make_entry_10001_is_refused_and_the_plugin_runs_on() {
    let r = Rig::prepared(vec![plug(A, &[])], with_files(10_000));
    let h = r.up(&[A]);
    // A new file would be entry 10,001: "no room" (the plugin's quota has
    // plenty left), and the plugin goes on.
    assert_eq!(r.ask(&h, A, write_op("new.bin", b"x")), Err(no_room()));
    assert_eq!(r.ask(&h, A, write_op("d/new.bin", b"x")), Err(no_room()));
    assert_eq!(r.state(A), Some(PluginState::Running));
    // What makes no entry still works, and a remove frees a place.
    assert_eq!(r.ask(&h, A, write_op("f1", b"abc")), Ok(Reply::Done));
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::Storage(StorageOp::Remove { name: "f2".into() })
        ),
        Ok(Reply::Done)
    );
    assert_eq!(r.ask(&h, A, write_op("new.bin", b"x")), Ok(Reply::Done));
    // The scan does not stop it: it is at the cap, not over its quota.
    steady(&r, &h, 9);
    assert_eq!(r.state(A), Some(PluginState::Running));
    // `list` holds every one of them (the cap and the list are one number).
    let Ok(Reply::Stored(all)) = r.ask(&h, A, Request::Storage(StorageOp::List)) else {
        panic!("a list")
    };
    assert_eq!(all.len(), 10_000);
}

#[test]
fn a_folder_over_the_cap_made_outside_is_not_stopped_by_the_scan() {
    // 12,000 files got in another way (a restored copy): over the cap, under
    // what a measuring looks at (20,000), under the quota.
    let r = Rig::prepared(vec![plug(A, &[])], with_files(12_000));
    let h = r.up(&[A]);
    steady(&r, &h, 9);
    assert_eq!(r.state(A), Some(PluginState::Running));
    // It can make no more, though.
    assert_eq!(r.ask(&h, A, write_op("new.bin", b"x")), Err(no_room()));
    // The scan does work: a real excess still stops it, so the quiet above
    // was a scan that found nothing wrong.
    let folder = r.data().join("plugins").join(A).join("data");
    std::fs::write(folder.join("big.bin"), vec![7u8; 20 << 20]).unwrap();
    wait_until("stopped for its storage", || {
        r.advance_alive(&h, 5);
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
}

// ---------------------------------------- file calls that cannot be served

#[test]
fn a_storage_call_for_a_plugin_that_is_off_or_stopped_is_not_allowed() {
    let mut small = plug(A, &[Permission::Files]);
    small.storage_bytes = 1000;
    let r = Rig::new(vec![small, plug(B, &[])]);
    let h = r.up(&[A, B]);
    let read_picked = Request::PickedRead {
        pick: 1,
        offset: 0,
        len: 10,
    };
    // Stopped (over its storage).
    let folder = r.data().join("plugins").join(A).join("data");
    std::fs::write(folder.join("big.bin"), vec![7u8; 4096]).unwrap();
    wait_until("stopped for its storage", || {
        r.advance_alive(&h, 5);
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert_eq!(
        r.ask(&h, A, write_op("late.bin", b"x")),
        Err(HostError::NotAllowed)
    );
    assert_eq!(
        r.ask(&h, A, read_picked.clone()),
        Err(HostError::NotAllowed)
    );
    assert!(!folder.join("late.bin").exists());
    // Off.
    r.engine.plugin_set_on(B, false).unwrap();
    r.wait_state(B, |s| *s == PluginState::Off);
    assert_eq!(
        r.ask(&h, B, read_op("a.bin", 10)),
        Err(HostError::NotAllowed)
    );
    assert_eq!(r.ask(&h, B, read_picked), Err(HostError::NotAllowed));
}

/// Opens a picked file for `plugin` the way the app does: the plugin asks,
/// the app is told, the person chooses `path`.
fn pick_file(r: &Rig, h: &FakeHost, plugin: &str, path: &std::path::Path) -> u64 {
    let rx = r.engine.subscribe();
    let n = 7_000;
    h.send(&FromHost::Request {
        plugin: PluginId(plugin.into()),
        req: ReqId(n),
        request: Request::PickFile {
            title: "t".into(),
            extensions: vec![],
        },
    });
    let end = Instant::now() + WAIT;
    let req = loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(dhruva_engine::EngineEvent::Plugins(
                dhruva_engine::plugins::PluginEvent::PickFile { req, .. },
            )) => break req,
            Ok(_) => {}
            Err(_) => panic!("the app was never asked"),
        }
    };
    r.engine.plugin_file_picked(req, Some(path.to_path_buf()));
    let Some(ToHost::Reply {
        result: Ok(Reply::Picked { pick, .. }),
        ..
    }) = h.wait_for(
        WAIT,
        |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
    )
    else {
        panic!("not picked")
    };
    pick
}

#[test]
fn picked_file_reads_are_not_held_to_the_100_calls_a_second_limit() {
    let r = Rig::new(vec![plug(A, &[Permission::Files, Permission::Notices])]);
    let h = r.up(&[A]);
    let file = r.dir.path().join("pick.bin");
    std::fs::write(&file, b"hello").unwrap();
    let pick = pick_file(&r, &h, A, &file);
    // 300 reads in a row, far over 100 in a second: none is rate limited.
    for _ in 0..300 {
        let res = r.ask(
            &h,
            A,
            Request::PickedRead {
                pick,
                offset: 0,
                len: 100,
            },
        );
        assert_eq!(res, Ok(Reply::Bytes(b"hello".to_vec())));
    }
    // And they did not use up the 100 of the other calls (the pick itself
    // was one of them).
    let (mut ok, mut limited) = (0, 0);
    for i in 0..150 {
        let res = r.ask(
            &h,
            A,
            Request::Notice(Notice {
                title: format!("Notice {i}"),
                text: "x".into(),
                level: Level::Info,
                sound: false,
            }),
        );
        match res {
            Ok(Reply::Done) => ok += 1,
            Err(HostError::RateLimited) => limited += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((ok, limited), (99, 51));
}

// ------------------------------------------------- the disk (fix round 1)

fn unloads(h: &FakeHost, id: &str) -> usize {
    h.count(|m| matches!(m, ToHost::Unload { plugin } if plugin.0 == id))
}

#[test]
fn a_plugin_over_its_storage_is_stopped() {
    let mut p = plug(A, &[]);
    p.storage_bytes = 1000;
    let r = Rig::new(vec![p]);
    let h = r.up(&[A]);
    // The folder is on the disk: something writes into it behind the engine's
    // back, and the scan still finds it.
    let folder = r.data().join("plugins").join(A).join("data");
    std::fs::write(folder.join("big.bin"), vec![7u8; 4096]).unwrap();
    wait_until("stopped for its storage", || {
        r.advance_alive(&h, 5);
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let Some(PluginState::Stopped { reason }) = r.state(A) else {
        panic!()
    };
    assert_eq!(reason, "It used more than its storage");
    wait_until("it was unloaded, so its files close", || {
        unloads(&h, A) == 1
    });
    // A stop, not a strike; and it stays stopped while it is still over.
    for _ in 0..5 {
        r.advance_alive(&h, 300);
    }
    assert!(
        matches!(r.state(A), Some(PluginState::Stopped { .. })),
        "{:?}",
        r.state(A)
    );
    assert_eq!(h.count(is_load), 1, "it was not loaded again");
    assert!(
        PluginStore::open(&r.data()).unwrap().strikes(A).is_empty(),
        "no strike"
    );
}

const MIB: u64 = 1 << 20;

fn notices(rx: &Receiver<dhruva_engine::EngineEvent>) -> usize {
    rx.try_iter()
        .filter(|e| {
            matches!(
                e,
                dhruva_engine::EngineEvent::Plugins(dhruva_engine::plugins::PluginEvent::Notice(_))
            )
        })
        .count()
}

#[test]
fn low_disk_stops_every_plugin() {
    let mut b = plug(B, &[]);
    b.storage_bytes = 0;
    let r = Rig::new(vec![plug(A, &[]), b]);
    let free = Arc::new(std::sync::atomic::AtomicU64::new(10_000 * MIB));
    {
        let f = free.clone();
        r.engine.plugin_set_free_space(Arc::new(move || {
            f.load(std::sync::atomic::Ordering::SeqCst)
        }));
    }
    let events = r.engine.subscribe();
    let h = r.up(&[A, B]);
    r.advance_alive(&h, 2);
    assert_eq!(r.state(A), Some(PluginState::Running));
    assert_eq!(notices(&events), 0);

    // Under 512 MiB: every plugin stops, one with no quota too. One notice,
    // however long the disk stays low.
    free.store(100 * MIB, std::sync::atomic::Ordering::SeqCst);
    wait_until("stopped for the disk", || {
        r.advance_alive(&h, 1);
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    let Some(PluginState::Stopped { reason }) = r.state(A) else {
        panic!()
    };
    assert_eq!(reason, "The disk is nearly full");
    wait_until("B stopped for the disk", || {
        r.advance_alive(&h, 1);
        matches!(r.state(B), Some(PluginState::Stopped { .. }))
    });
    wait_until("both were unloaded", || {
        unloads(&h, A) == 1 && unloads(&h, B) == 1
    });
    for _ in 0..5 {
        r.advance_alive(&h, 1);
    }
    assert_eq!(notices(&events), 1);
    assert_eq!(
        r.engine.plugins_off_reason().as_deref(),
        Some("Plugins stopped: the disk is nearly full")
    );
    assert!(
        PluginStore::open(&r.data()).unwrap().strikes(A).is_empty(),
        "no strike"
    );

    // Between the two limits: still stopped.
    free.store(600 * MIB, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..5 {
        r.advance_alive(&h, 1);
    }
    assert!(matches!(r.state(A), Some(PluginState::Stopped { .. })));
    assert_eq!(h.count(is_load), 2, "no new load yet (A and B once each)");

    // Above 768 MiB: they come back.
    free.store(800 * MIB, std::sync::atomic::Ordering::SeqCst);
    r.advance_alive(&h, 1);
    for _ in 0..2 {
        let Some(ToHost::Load { plugin, .. }) = h.wait_for(WAIT, is_load) else {
            panic!("no load after the disk cleared")
        };
        h.send(&FromHost::Loaded {
            plugin,
            offers: offers_with(vec![EventKind::Fix], None),
            compiled: None,
            tools: Vec::new(),
        });
    }
    r.wait_state(A, |s| *s == PluginState::Running);
    r.wait_state(B, |s| *s == PluginState::Running);
    assert_eq!(r.engine.plugins_off_reason(), None);
    assert_eq!(notices(&events), 0, "nothing more is announced");
}

// -------------------------------------------- fair navigation reads (round 1)

fn read_marks_request(plugin: &str, n: u64) -> FromHost {
    FromHost::Request {
        plugin: PluginId(plugin.into()),
        req: ReqId(n),
        request: Request::ReadTracks {
            page: 0,
            page_size: 100,
        },
    }
}

/// The case; returns how long B's read took.
fn slow_nav_read_case() -> Duration {
    let r = Rig::new(vec![plug(A, &nav_perms()), plug(B, &nav_perms())]);
    r.engine.plugin_set_nav_delay_ms(300);
    let h = r.up(&[A, B]);
    // A floods the reads.
    for n in 0..20 {
        h.send(&read_marks_request(A, 1000 + n));
    }
    // B's one read is answered (or told "busy") well inside its 2 s.
    let t = Instant::now();
    let got = r.ask(&h, B, Request::ReadMark(uuid::Uuid::new_v4().to_string()));
    let took = t.elapsed();
    assert!(got.is_ok() || got == Err(HostError::Busy), "B got {got:?}");
    // At most 4 of A's reads wait at a time; the other 16 are told "busy" at
    // once (and one that waits over 500 ms is told so unread).
    let busy = || {
        h.count(
            |m| matches!(m, ToHost::Reply { req, result: Err(HostError::Busy) } if req.0 >= 1000),
        )
    };
    wait_until("A's extra reads are refused", || busy() >= 16);
    assert!(busy() < 20, "some of A's reads were answered");
    took
}

#[test]
fn a_slow_nav_read_for_one_plugin_does_not_hold_up_another() {
    // B is answered (or told "busy"); how soon is the `_timing` test.
    slow_nav_read_case();
}

#[test]
#[ignore = "timing: cargo test --release -p dhruva-engine --test plugin_services -- --ignored"]
fn a_slow_nav_read_for_one_plugin_does_not_hold_up_another_timing() {
    let took = slow_nav_read_case();
    assert!(
        took < Duration::from_millis(1600),
        "B waited {took:?} behind A"
    );
}

#[test]
fn a_nav_read_over_its_budget_is_refused() {
    let r = Rig::new(vec![plug(A, &nav_perms())]);
    r.engine.plugin_set_nav_delay_ms(700);
    let h = r.up(&[A]);
    assert_eq!(
        r.ask(&h, A, Request::ReadRoutes),
        Err(HostError::TooLarge),
        "a read that takes over 500 ms is too big"
    );
    // Not a fault of the plugin.
    assert_eq!(r.state(A), Some(PluginState::Running));
    r.engine.plugin_set_nav_delay_ms(0);
    assert!(matches!(
        r.ask(&h, A, Request::ReadRoutes),
        Ok(Reply::Routes(_))
    ));
}

// -------------------------------------- live position needs Position (D1)

fn follow_count(h: &FakeHost, id: &str) -> usize {
    h.count(|m| {
        matches!(m, ToHost::Call { plugin, call: Call::Event(Event::Follow(_)), .. } if plugin.0 == id)
    })
}

#[test]
fn what_shows_the_live_position_needs_position_as_well_as_routes_read() {
    // A may read routes only; B may read routes and the position.
    let r = Rig::new(vec![
        plug(A, &[Permission::RoutesRead]),
        plug(B, &nav_perms()),
    ]);
    let route = Route {
        id: uuid::Uuid::new_v4(),
        name: "Out".into(),
        points: vec![wp("w1", 15.0, 73.8), wp("w2", 15.5, 73.8)],
    };
    r.engine.save_route(&route).unwrap();
    let old = r.engine.start_track("Old").unwrap();
    for i in 0..6 {
        r.clock.advance(30);
        r.fix_lat(15.0 + f64::from(i) * 0.002);
    }
    r.engine.stop_track().unwrap();
    let live = r.engine.start_track("Live").unwrap();
    let h = r.up_with(
        &[A, B],
        offers_with(vec![EventKind::ActiveRoute, EventKind::Follow], None),
    );
    r.engine.activate_route(route.id).unwrap();
    for i in 0..4 {
        r.clock.advance(30);
        r.fix_lat(15.1 + f64::from(i) * 0.002);
    }
    // B gets the follow event; A is told of the route but not of the boat.
    // Every call is answered, so the next one can follow.
    let (mut b_follow, mut a_route) = (false, false);
    while !(b_follow && a_route) {
        let Some(ToHost::Call { id, plugin, call }) =
            h.wait_for(WAIT, |m| matches!(m, ToHost::Call { .. }))
        else {
            panic!("missing events: B follow {b_follow}, A route {a_route}")
        };
        match call {
            Call::Event(Event::Follow(_)) if plugin.0 == B => b_follow = true,
            Call::Event(Event::ActiveRoute(Some(_))) if plugin.0 == A => a_route = true,
            _ => {}
        }
        done(&h, id);
    }
    r.engine.plugins_barrier();
    assert_eq!(follow_count(&h, A), 0, "A has no follow event");

    // ReadActive: the route for both, the follow status for B only.
    let active = |who: &str| {
        let Ok(Reply::Active {
            route,
            points,
            follow,
        }) = r.ask(&h, who, Request::ReadActive { max_points: 100 })
        else {
            panic!()
        };
        (route, points, follow)
    };
    wait_until("B sees the follow status", || active(B).2.is_some());
    let (ra, pa, fa) = active(A);
    assert!(ra.is_some() && pa.len() == 2, "A still reads the route");
    assert!(fa.is_none(), "A must not see where the boat is");

    // Tracks: the finished one for both; the one being recorded for B only.
    let list = |who: &str| {
        let Ok(Reply::Tracks { items, total }) = r.ask(
            &h,
            who,
            Request::ReadTracks {
                page: 0,
                page_size: 10,
            },
        ) else {
            panic!()
        };
        (items.into_iter().map(|t| t.id).collect::<Vec<_>>(), total)
    };
    let (a_ids, a_total) = list(A);
    assert_eq!((a_ids, a_total), (vec![old.to_string()], 1));
    let (mut b_ids, b_total) = list(B);
    b_ids.sort();
    let mut want = vec![old.to_string(), live.to_string()];
    want.sort();
    assert_eq!((b_ids, b_total), (want, 2));
    let track = |who: &str, id: &str| {
        r.ask(
            &h,
            who,
            Request::ReadTrack {
                id: id.to_string(),
                from_utc_ms: None,
                to_utc_ms: None,
                max_points: 100,
            },
        )
    };
    assert!(matches!(track(A, &old.to_string()), Ok(Reply::Track(_))));
    assert!(matches!(track(B, &live.to_string()), Ok(Reply::Track(_))));
    // A gets the answer it would get for a track that is not there.
    let missing = uuid::Uuid::new_v4().to_string();
    let hidden = track(A, &live.to_string());
    assert!(hidden.is_err(), "{hidden:?}");
    assert_eq!(hidden, track(A, &missing));
}

// ------------------------------------------------------------ after the safety-store rebase

#[test]
fn a_followed_route_restored_at_start_is_seen_by_plugins() {
    let route = Route {
        id: uuid::Uuid::new_v4(),
        name: "Out".into(),
        points: vec![wp("w1", 15.0, 73.8), wp("w2", 15.5, 73.8)],
    };
    let r = Rig::prepared(vec![plug(A, &nav_perms())], |data| {
        // An earlier run followed the route.
        let clock = FakeClock::new();
        let mut cfg = common::config(data.parent().unwrap(), &clock);
        cfg.plugins_disabled = true;
        let e = common::open(cfg);
        e.save_route(&route).unwrap();
        e.activate_route(route.id).unwrap();
    });
    assert_eq!(r.engine.active_route_id(), Some(route.id));
    let h = r.up(&[A]);
    let Ok(Reply::Active {
        route: got, points, ..
    }) = r.ask(&h, A, Request::ReadActive { max_points: 100 })
    else {
        panic!()
    };
    assert_eq!(got.map(|g| g.id), Some(route.id.to_string()));
    assert_eq!(points.len(), 2);
}

#[test]
fn plugins_start_and_reads_fail_cleanly_when_the_main_file_is_broken() {
    let r = Rig::prepared(vec![plug(A, &nav_perms())], |data| {
        std::fs::write(data.join("dhruva.sqlite"), vec![0x5a_u8; 20_000]).unwrap();
    });
    let h = r.up(&[A]);
    let got = r.ask(&h, A, Request::ReadMark(uuid::Uuid::new_v4().to_string()));
    assert!(
        !matches!(got, Ok(Reply::Mark(Some(_)))),
        "no mark from a broken file: {got:?}"
    );
    assert_eq!(r.state(A), Some(PluginState::Running));
}

#[test]
fn settings_and_schema_can_be_read_by_the_app() {
    let r = Rig::new(vec![plug(A, &[])]);
    // No host has loaded the plugin yet: no page, and the settings are
    // empty.
    assert_eq!(r.engine.plugin_settings_schema(A), None);
    assert_eq!(r.engine.plugin_settings(A).unwrap(), "{}");
    let _h = r.up_with(&[A], offers_with(vec![], Some(SCHEMA)));
    assert_eq!(r.engine.plugin_settings_schema(A).as_deref(), Some(SCHEMA));
    assert_eq!(r.engine.plugin_settings_schema(B), None);
    // What was never saved shows the defaults of the page.
    let v = json(&r.engine.plugin_settings(A).unwrap());
    assert_eq!(v["count"], 3);
    r.engine
        .plugin_set_settings(A, r#"{"ring_step_nm": 2}"#)
        .unwrap();
    let v = json(&r.engine.plugin_settings(A).unwrap());
    assert_eq!(v["ring_step_nm"], 2);
    assert_eq!(v["count"], 3);
    // A plugin that is not installed has no settings.
    assert!(matches!(
        r.engine.plugin_settings(B),
        Err(dhruva_engine::EngineError::NotFound)
    ));
}
