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

const WAIT: Duration = Duration::from_secs(10);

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
        };
        let engine = common::open(cfg);
        Rig {
            dir,
            clock,
            time,
            hosts,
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

#[test]
fn the_data_folder_is_handed_over_as_a_handle() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.host();
    let Some(ToHost::Load { data_dir, .. }) = h.wait_for(WAIT, is_load) else {
        panic!()
    };
    assert_eq!(data_dir, Some(FdIndex(0)));
    let folder = r.data().join("plugins").join(A).join("data");
    assert!(folder.is_dir(), "{folder:?}");
    let fds = std::mem::take(&mut *h.ctl().fds.lock().unwrap());
    assert_eq!(fds.len(), 1, "the handle arrived with the Load frame");
    let f = std::fs::File::from(fds.into_iter().next().unwrap());
    assert!(f.metadata().unwrap().is_dir());
}

#[test]
fn storage_over_quota_refused() {
    let mut p = plug(A, &[Permission::Network]);
    p.storage_bytes = 1000;
    let r = Rig::new(vec![p]);
    let folder = r.data().join("plugins").join(A).join("data");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    std::fs::write(folder.join("sub").join("big.bin"), vec![7u8; 4096]).unwrap();
    let h = r.up(&[A]);
    let fetch = |to_file: Option<&str>| {
        Request::Fetch(FetchRequest {
            method: HttpMethod::Get,
            url: "https://example.org/a".into(),
            headers: vec![],
            body: vec![],
            to_file: to_file.map(str::to_string),
        })
    };
    // A write request is refused once the scan has seen the folder is
    // over its limit.
    wait_until("over quota seen", || {
        r.advance(5);
        r.ask(&h, A, fetch(Some("f.bin"))) == Err(HostError::TooLarge)
    });
    // A request that writes nothing is not a write.
    assert!(!matches!(
        r.ask(&h, A, fetch(None)),
        Err(HostError::TooLarge)
    ));
    // Space is freed: writes are allowed again after the next scan.
    std::fs::remove_file(folder.join("sub").join("big.bin")).unwrap();
    wait_until("under quota again", || {
        r.advance(5);
        r.ask(&h, A, fetch(Some("f.bin"))) != Err(HostError::TooLarge)
    });
}
