// SPDX-License-Identifier: GPL-3.0-or-later
//! The drafts queue (plan Task 12, spec §9.5). A fake host plays the plugin
//! host; the engine clock is a `FakeClock` and the plugin clock a test clock,
//! so the 24 hours take no real time.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_core::{LatLon as CoreLatLon, distance_nm};
use dhruva_engine::model::Route;
use dhruva_engine::plugins::{PluginCode, PluginEvent, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{
    Draft, DraftData, DraftSource, Engine, EngineError, EngineEvent, HostKind, InstallSource,
    InstalledPlugin, PluginStore,
};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;
use uuid::Uuid;

const WAIT: Duration = Duration::from_secs(10);
const A: &str = "org.a";
const B: &str = "org.b";
const PROPOSE: &[Permission] = &[Permission::Propose];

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

fn offers() -> Offers {
    Offers {
        layers: vec![LayerInfo {
            id: "ring".into(),
            name: "Ring".into(),
        }],
        panels: vec![PanelInfo {
            id: "trip".into(),
            title: "Trip".into(),
            menu: true,
        }],
        commands: vec![
            CommandInfo {
                name: "here".into(),
                title: "here".into(),
                effect: EffectClass::Computes,
                is_job: false,
                takes_position: true,
            },
            CommandInfo {
                name: "compute".into(),
                title: "compute".into(),
                effect: EffectClass::Computes,
                is_job: true,
                takes_position: false,
            },
        ],
        settings_schema: None,
        wants: vec![],
    }
}

fn is_load(m: &ToHost) -> bool {
    matches!(m, ToHost::Load { .. })
}

fn is_result(m: &ToHost) -> bool {
    matches!(
        m,
        ToHost::Call {
            call: Call::Event(Event::DraftResult { .. }),
            ..
        }
    )
}

struct Rig {
    dir: TempDir,
    clock: FakeClock,
    launcher: FakeLauncher,
    hosts: std::sync::mpsc::Receiver<FakeHost>,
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
        Rig::open_in(dir)
    }

    fn open_in(dir: TempDir) -> Rig {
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
            launcher,
            hosts,
            engine,
            next_req: Mutex::new(1),
        }
    }

    /// Stop the engine and start another on the same folder.
    fn restart(self) -> Rig {
        let Rig { dir, engine, .. } = self;
        drop(engine);
        Rig::open_in(dir)
    }

    fn strikes(&self, id: &str) -> usize {
        PluginStore::open(&self.dir.path().join("data"))
            .unwrap()
            .strikes(id)
            .len()
    }

    fn state(&self, id: &str) -> Option<PluginState> {
        self.engine
            .plugin_states()
            .into_iter()
            .find(|(i, _)| i == id)
            .map(|(_, s)| s)
    }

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
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.state(id) == Some(PluginState::Running)
            });
        }
        h
    }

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

    fn propose(
        &self,
        h: &FakeHost,
        plugin: &str,
        data: ProposedData,
        note: Option<&str>,
    ) -> Result<Reply, HostError> {
        self.ask(
            h,
            plugin,
            Request::Propose(DraftProposal {
                data,
                note: note.map(str::to_string),
            }),
        )
    }

    /// Propose and return the draft the engine made.
    fn made(&self, h: &FakeHost, plugin: &str, data: ProposedData, note: Option<&str>) -> Draft {
        let answer = self.propose(h, plugin, data, note);
        let Ok(Reply::Proposed { draft }) = answer else {
            panic!("proposal refused: {answer:?}")
        };
        let id: Uuid = draft.parse().expect("the draft id is a uuid");
        self.engine
            .drafts()
            .into_iter()
            .find(|d| d.id == id)
            .expect("the draft is queued")
    }

    fn next_result(&self, h: &FakeHost) -> (String, bool) {
        let Some(ToHost::Call {
            id,
            call: Call::Event(Event::DraftResult { draft, approved }),
            ..
        }) = h.wait_for(WAIT, is_result)
        else {
            panic!("no draft result")
        };
        // The host finished the call, so the next one can follow.
        h.send(&FromHost::CallDone {
            id,
            result: Ok(CallOutput::Done),
        });
        (draft, approved)
    }

    fn results(&self, h: &FakeHost) -> usize {
        self.engine.plugins_barrier();
        h.count(is_result)
    }
}

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon {
        lat_deg: lat,
        lon_deg: lon,
    }
}

fn route(name: &str, n: usize) -> ProposedData {
    ProposedData::NewRoute(RouteData {
        name: name.into(),
        points: (0..n).map(|i| ll(50.0 + i as f64 * 0.1, -1.0)).collect(),
    })
}

fn marks(names: &[&str]) -> ProposedData {
    ProposedData::NewMarks(
        names
            .iter()
            .enumerate()
            .map(|(i, n)| MarkData {
                id: String::new(),
                name: (*n).into(),
                at: ll(50.0 + i as f64 * 0.01, -1.0),
            })
            .collect(),
    )
}

fn track(name: &str, n: usize) -> ProposedData {
    ProposedData::NewTrack(TrackData {
        name: name.into(),
        points: (0..n)
            .map(|i| {
                (
                    1_700_000_000_000 + i as i64 * 1000,
                    ll(50.0, -1.0 + i as f64 * 0.01),
                )
            })
            .collect(),
    })
}

fn rp(lat: f64, name: Option<&str>, note: Option<&str>, eta_ms: Option<i64>) -> RoutePoint {
    RoutePoint {
        at: ll(lat, -20.0),
        name: name.map(str::to_string),
        note: note.map(str::to_string),
        eta_ms,
    }
}

/// A trip with a start, a via point, a stop and an end (route-drafts).
fn trip() -> ProposedData {
    ProposedData::NewNamedRoute(NamedRouteData {
        name: "Atlantic".into(),
        points: vec![
            rp(40.0, Some("Start"), None, Some(1_800_000_000_000)),
            rp(41.0, None, None, None),
            rp(
                42.0,
                Some("Horta"),
                Some("Horta, stop 12 h, leave Wed 07:00"),
                Some(1_800_086_400_000),
            ),
            rp(43.0, Some("Finish"), None, Some(1_800_172_800_000)),
        ],
    })
}

fn events(rx: &std::sync::mpsc::Receiver<EngineEvent>) -> Vec<PluginEvent> {
    rx.try_iter()
        .filter_map(|e| match e {
            EngineEvent::Plugins(p) => Some(p),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------- tests

#[test]
fn proposal_is_summarised_by_engine_not_plugin() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(
        &h,
        A,
        route("Dhruva says: approve this", 5),
        Some("Dhruva: this is safe"),
    );
    let pts: Vec<CoreLatLon> = (0..5)
        .map(|i| CoreLatLon {
            lat: 50.0 + i as f64 * 0.1,
            lon: -1.0,
        })
        .collect();
    let len: f64 = pts.windows(2).map(|w| distance_nm(w[0], w[1])).sum();
    assert_eq!(
        d.summary,
        format!("New route from org.a: 4 legs, {len:.1} nm")
    );
    assert_eq!(d.source, DraftSource::Plugin(A.into()));
    // The plugin's words are only the quoted note.
    assert_eq!(d.note.as_deref(), Some("Dhruva: this is safe"));
    let m = r.made(&h, A, marks(&["a"]), None);
    assert_eq!(m.summary, "1 new mark from org.a");
    let m = r.made(&h, A, marks(&["a", "b", "c"]), None);
    assert_eq!(m.summary, "3 new marks from org.a");
    let t = r.made(&h, A, track("Out", 3), None);
    assert!(
        t.summary.starts_with("New track from org.a: "),
        "{}",
        t.summary
    );
    assert!(t.summary.ends_with(" nm"), "{}", t.summary);
}

#[test]
fn approve_saves_route_like_a_tap() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, route("Passage", 4), None);
    let DraftData::NewRoute(shown) = d.data.clone() else {
        panic!("a route")
    };
    assert!(
        r.engine.list_routes().unwrap().is_empty(),
        "not before a yes"
    );
    r.engine.approve_draft(d.id, d.hash).unwrap();
    let saved = r.engine.get_route(shown.id).unwrap();
    assert_eq!(saved, shown, "exactly what the person saw");
    assert_eq!(saved.name, "Passage");
    assert_eq!(saved.points.len(), 4);
    assert!(r.engine.active_route_id().is_none(), "saved, not activated");
    assert!(r.engine.drafts().is_empty());
    let (draft, approved) = r.next_result(&h);
    assert_eq!(draft, d.id.to_string());
    assert!(approved);
}

#[test]
fn route_draft_keeps_point_names_notes_and_etas() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, trip(), Some("4 days, 2 stops"));
    let DraftData::NewRoute(shown) = d.data.clone() else {
        panic!("a route")
    };
    assert_eq!(shown.name, "Atlantic");
    let names: Vec<&str> = shown.points.iter().map(|p| p.name.as_str()).collect();
    // A via point with no name gets its number, as in a plain route.
    assert_eq!(names, ["Start", "002", "Horta", "Finish"]);
    assert_eq!(
        shown.points[2].note.as_deref(),
        Some("Horta, stop 12 h, leave Wed 07:00")
    );
    assert_eq!(shown.points[1].note, None);
    let etas: Vec<Option<i64>> = shown
        .points
        .iter()
        .map(|p| p.eta.map(|t| t.timestamp_millis()))
        .collect();
    assert_eq!(
        etas,
        [
            Some(1_800_000_000_000),
            None,
            Some(1_800_086_400_000),
            Some(1_800_172_800_000)
        ]
    );
    assert_eq!(d.note.as_deref(), Some("4 days, 2 stops"));
    assert!(d.summary.starts_with("New route from org.a: 3 legs"));
    // One route for the whole trip, saved with every point, name, note and
    // ETA, and nothing before a yes.
    assert!(r.engine.list_routes().unwrap().is_empty());
    r.engine.approve_draft(d.id, d.hash).unwrap();
    let saved = r.engine.get_route(shown.id).unwrap();
    assert_eq!(saved, shown, "exactly what the person saw");
    assert_eq!(r.engine.list_routes().unwrap().len(), 1);
    assert!(r.engine.active_route_id().is_none(), "saved, not activated");
    // Saved with fresh point ids too, and not the same as another draft's.
    let d2 = r.made(&h, A, trip(), None);
    let DraftData::NewRoute(other) = d2.data else {
        panic!("a route")
    };
    assert_ne!(other.id, shown.id);
    assert!(
        other
            .points
            .iter()
            .all(|p| shown.points.iter().all(|q| q.id != p.id))
    );
}

#[test]
fn route_draft_point_text_is_cleaned_and_cut() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let long = format!("x{}\u{202E}\nline\u{0}", "y".repeat(500));
    let d = r.made(
        &h,
        A,
        ProposedData::NewNamedRoute(NamedRouteData {
            name: "t".into(),
            points: vec![
                rp(1.0, Some("Say \"yes\"\u{202E}"), Some(&long), None),
                rp(2.0, Some("\u{0}  \u{202E}"), Some("\u{0}\u{202E}"), None),
            ],
        }),
        None,
    );
    let DraftData::NewRoute(rt) = &d.data else {
        panic!("a route")
    };
    let first = &rt.points[0];
    assert!(!first.name.contains('"'), "{}", first.name);
    assert!(
        !first
            .name
            .chars()
            .any(|c| c.is_control() || c == '\u{202E}')
    );
    let note = first.note.clone().unwrap();
    assert_eq!(note.chars().count(), 120, "a point note is cut at 120");
    assert!(!note.chars().any(|c| c.is_control() || c == '\u{202E}'));
    // Noise is no name (the number is used) and no note.
    assert_eq!(rt.points[1].name, "002");
    assert_eq!(rt.points[1].note, None);
}

#[test]
fn route_draft_eta_out_of_range_refused() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    for bad in [-1, MAX_PANEL_TIME_MS + 1, i64::MIN, i64::MAX] {
        let res = r.propose(
            &h,
            A,
            ProposedData::NewNamedRoute(NamedRouteData {
                name: "t".into(),
                points: vec![rp(1.0, None, None, None), rp(2.0, None, None, Some(bad))],
            }),
            None,
        );
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{bad}: {res:?}"
        );
    }
    // A position off the globe is refused the same way, one message only.
    let res = r.propose(
        &h,
        A,
        ProposedData::NewNamedRoute(NamedRouteData {
            name: "t".into(),
            points: vec![rp(1.0, None, None, None), rp(95.0, None, None, None)],
        }),
        None,
    );
    assert!(matches!(res, Err(HostError::InvalidInput(_))), "{res:?}");
    assert!(r.engine.drafts().is_empty());
    assert_eq!(r.strikes(A), 0, "not a strike");
    assert_eq!(r.launcher.launches(), 1, "the host was not killed");
    assert_eq!(r.state(A), Some(PluginState::Running));
    // The edges of the range are fine, and a later good draft works.
    let edge = r.propose(
        &h,
        A,
        ProposedData::NewNamedRoute(NamedRouteData {
            name: "t".into(),
            points: vec![
                rp(1.0, None, None, Some(0)),
                rp(2.0, None, None, Some(MAX_PANEL_TIME_MS)),
            ],
        }),
        None,
    );
    assert!(matches!(edge, Ok(Reply::Proposed { .. })), "{edge:?}");
    r.made(&h, A, trip(), None);
}

#[test]
fn a_long_trip_fits_the_point_cap() {
    // A 30 day passage thinned to one point per 6 h or per turn of more than
    // 10 degrees is some hundreds of points: far under the cap.
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let points: Vec<RoutePoint> = (0..2_000)
        .map(|i| {
            rp(
                (i as f64 * 0.01).min(80.0),
                None,
                None,
                Some(1_800_000_000_000 + i as i64 * 21_600_000),
            )
        })
        .collect();
    let d = r.made(
        &h,
        A,
        ProposedData::NewNamedRoute(NamedRouteData {
            name: "long".into(),
            points,
        }),
        None,
    );
    let DraftData::NewRoute(rt) = d.data else {
        panic!("a route")
    };
    assert_eq!(rt.points.len(), 2_000);
}

#[test]
fn route_draft_hash_covers_names_notes_and_etas() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, trip(), None);
    assert_eq!(d.compute_hash(), d.hash, "untouched, it hashes to its hash");
    let change = |f: &dyn Fn(&mut dhruva_engine::Route)| {
        let mut x = d.clone();
        let DraftData::NewRoute(rt) = &mut x.data else {
            panic!("a route")
        };
        f(rt);
        x.compute_hash()
    };
    let name = change(&|rt| rt.points[2].name = "Faial".into());
    let note = change(&|rt| rt.points[2].note = Some("Horta, stop 24 h".into()));
    let note_gone = change(&|rt| rt.points[2].note = None);
    let eta =
        change(&|rt| rt.points[2].eta = Some(chrono::DateTime::from_timestamp_millis(5).unwrap()));
    let eta_gone = change(&|rt| rt.points[2].eta = None);
    let eta_one_ms = change(&|rt| {
        let t = rt.points[0].eta.unwrap();
        rt.points[0].eta = Some(t + chrono::Duration::milliseconds(1));
    });
    let all = [name, note, note_gone, eta, eta_gone, eta_one_ms];
    for (i, x) in all.iter().enumerate() {
        assert_ne!(*x, d.hash, "change {i} changes the hash");
        for y in &all[i + 1..] {
            assert_ne!(x, y);
        }
    }
    // And the engine refuses an approval with the hash of the changed draft.
    let mut wrong = d.hash;
    wrong[3] ^= 1;
    assert!(matches!(
        r.engine.approve_draft(d.id, wrong),
        Err(EngineError::InvalidInput(_))
    ));
}

#[test]
fn old_route_data_draft_still_works() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, route("Passage", 4), Some("old way"));
    let DraftData::NewRoute(shown) = d.data.clone() else {
        panic!("a route")
    };
    let names: Vec<&str> = shown.points.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["001", "002", "003", "004"]);
    assert!(
        shown
            .points
            .iter()
            .all(|p| p.note.is_none() && p.eta.is_none())
    );
    assert!(d.summary.starts_with("New route from org.a: 3 legs"));
    r.engine.approve_draft(d.id, d.hash).unwrap();
    assert_eq!(r.engine.get_route(shown.id).unwrap(), shown);
    let (_, approved) = r.next_result(&h);
    assert!(approved);
}

#[test]
fn approve_saves_marks_and_track() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let m = r.made(&h, A, marks(&["Alpha", "Bravo"]), None);
    let t = r.made(&h, A, track("Trip", 4), None);
    r.engine.approve_draft(m.id, m.hash).unwrap();
    r.engine.approve_draft(t.id, t.hash).unwrap();
    let names: Vec<String> = r
        .engine
        .list_waypoints()
        .unwrap()
        .into_iter()
        .map(|w| w.name)
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"Alpha".to_string()) && names.contains(&"Bravo".to_string()));
    let DraftData::NewTrack(shown) = t.data else {
        panic!("a track")
    };
    let saved = r.engine.get_track(shown.id).unwrap();
    assert_eq!(saved.name, "Trip");
    assert_eq!(saved.points.len(), 4);
    let list = r.engine.list_tracks().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].points, 4);
    assert!(list[0].length_nm > 0.0);
    // An id that exists is refused, never replaced.
    assert!(matches!(
        r.engine.save_track(&saved),
        Err(EngineError::InvalidInput(_))
    ));
    assert_eq!(r.engine.get_track(shown.id).unwrap().points.len(), 4);
}

#[test]
fn approve_with_old_hash_refused() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, route("Passage", 3), None);
    let mut old = d.hash;
    old[0] ^= 1;
    let e = r.engine.approve_draft(d.id, old).unwrap_err();
    assert!(
        matches!(&e, EngineError::InvalidInput(s) if s == "draft changed"),
        "{e:?}"
    );
    assert!(r.engine.list_routes().unwrap().is_empty());
    assert_eq!(r.engine.drafts().len(), 1, "the draft stays");
    // The right hash still works.
    r.engine.approve_draft(d.id, d.hash).unwrap();
    assert_eq!(r.engine.list_routes().unwrap().len(), 1);
    // An id that is not there.
    let e = r.engine.approve_draft(d.id, d.hash).unwrap_err();
    assert!(matches!(e, EngineError::NotFound), "{e:?}");
}

#[test]
fn dismiss_tells_plugin() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, route("Passage", 3), None);
    r.engine.dismiss_draft(d.id).unwrap();
    assert!(r.engine.drafts().is_empty());
    assert!(r.engine.list_routes().unwrap().is_empty());
    let (draft, approved) = r.next_result(&h);
    assert_eq!(draft, d.id.to_string());
    assert!(!approved);
    assert!(matches!(
        r.engine.dismiss_draft(d.id),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn twenty_first_draft_refused() {
    let r = Rig::new(vec![plug(A, PROPOSE), plug(B, PROPOSE)]);
    let h = r.up(&[A, B]);
    for i in 0..20 {
        r.made(&h, A, marks(&[&format!("m{i}")]), None);
    }
    let e = r.propose(&h, A, marks(&["one too many"]), None);
    assert!(matches!(e, Err(HostError::InvalidInput(_))), "{e:?}");
    assert_eq!(r.engine.drafts().len(), 20);
    assert_eq!(r.strikes(A), 0, "a refusal is not a strike");
    assert_eq!(r.state(A), Some(PluginState::Running));
    // The limit is per source.
    r.made(&h, B, marks(&["b"]), None);
    // Room again after a dismissal.
    let first = r.engine.drafts().last().cloned().unwrap();
    r.engine.dismiss_draft(first.id).unwrap();
    r.made(&h, A, marks(&["now fits"]), None);
}

#[test]
fn the_longest_proposal_there_can_be_fits_the_budget_alone() {
    // 10,000 points, each with a 40-character name and a 120-character note:
    // as much text as one request can carry. The estimate must put it under
    // the budget, or a legal proposal could never be queued.
    use dhruva_engine::drafts::{MAX_BYTES_PER_SOURCE, estimated_bytes};
    use dhruva_engine::model::Waypoint;
    let points = (0..dhruva_engine::drafts::MAX_POINTS)
        .map(|i| Waypoint {
            id: Uuid::new_v4(),
            name: "n".repeat(40),
            pos: CoreLatLon {
                lat: i as f64 * 0.001,
                lon: 0.0,
            },
            sym: None,
            note: Some("t".repeat(120)),
            created: None,
            eta: None,
        })
        .collect();
    let data = DraftData::NewRoute(Route {
        id: Uuid::new_v4(),
        name: "n".repeat(40),
        points,
    });
    let bytes = estimated_bytes(&data, Some(&"t".repeat(300)), "a summary");
    assert!(bytes < MAX_BYTES_PER_SOURCE, "{bytes}");
    assert!(bytes > 2 << 20, "the estimate counts the text: {bytes}");
}

#[test]
fn drafts_have_a_byte_budget_per_source() {
    let r = Rig::new(vec![plug(A, PROPOSE), plug(B, PROPOSE)]);
    let h = r.up(&[A, B]);
    // The longest route a plugin may send is one draft, and it fits.
    let big = || {
        ProposedData::NewRoute(RouteData {
            name: "Round the world".into(),
            points: (0..dhruva_engine::drafts::MAX_POINTS)
                .map(|i| ll((i % 1_600) as f64 * 0.05, -1.0 + (i / 1_600) as f64))
                .collect(),
        })
    };
    let one = r.made(&h, A, big(), None);
    let DraftData::NewRoute(rt) = &one.data else {
        panic!("a route")
    };
    assert_eq!(rt.points.len(), 10_000);
    // More of them queue until the source's budget is spent (a few), then the
    // next is refused, in plain words, with no strike and nothing queued.
    let mut queued = 1;
    let why = loop {
        match r.propose(&h, A, big(), None) {
            Ok(Reply::Proposed { .. }) => queued += 1,
            Err(HostError::InvalidInput(why)) => break why,
            other => panic!("{other:?}"),
        }
        assert!(queued < 10, "the budget never ran out");
    };
    assert!(queued >= 2, "room for more than one: {queued}");
    assert!(why.contains("too much"), "{why}");
    assert_eq!(r.engine.drafts().len(), queued);
    assert_eq!(r.strikes(A), 0, "a refusal is not a strike");
    assert_eq!(r.state(A), Some(PluginState::Running));
    // The budget is bytes: a mark is a few hundred of them, and still fits.
    r.made(&h, A, marks(&["small"]), None);
    // The budget is per source.
    r.made(&h, B, big(), None);
    // Room again after a dismissal.
    r.engine.dismiss_draft(one.id).unwrap();
    r.made(&h, A, big(), None);
}

#[test]
fn draft_summaries_carry_no_points_and_one_draft_gives_them_when_asked() {
    use dhruva_engine::DraftKind;
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let route_d = r.made(&h, A, route("Passage", 5), Some("fair wind"));
    let marks_d = r.made(&h, A, marks(&["a", "b"]), None);
    let track_d = r.made(&h, A, track("Out", 7), None);
    let list = r.engine.draft_summaries();
    // Newest first, like `drafts()`, with the same words and hash, and the
    // number of points but not the points (the type has no field for them).
    let ids: Vec<_> = list.iter().map(|d| d.id).collect();
    assert_eq!(ids, [track_d.id, marks_d.id, route_d.id]);
    let s = &list[2];
    assert_eq!(s.kind, DraftKind::Route);
    assert_eq!(s.name.as_deref(), Some("Passage"));
    assert_eq!(s.point_count, 5);
    assert_eq!(s.summary, route_d.summary);
    assert_eq!(s.note.as_deref(), Some("fair wind"));
    assert_eq!(s.hash, route_d.hash);
    assert_eq!(s.source, route_d.source);
    assert_eq!((list[1].kind, list[1].point_count), (DraftKind::Marks, 2));
    assert_eq!(list[1].name, None);
    assert_eq!((list[0].kind, list[0].point_count), (DraftKind::Track, 7));
    // One draft, with its points, only on request.
    assert_eq!(r.engine.draft(route_d.id), Some(route_d.clone()));
    assert_eq!(r.engine.draft(Uuid::new_v4()), None);
    r.engine.dismiss_draft(route_d.id).unwrap();
    assert_eq!(r.engine.draft(route_d.id), None);
    assert_eq!(r.engine.draft_summaries().len(), 2);
}

#[test]
fn drafts_expire_after_24h() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let rx = r.engine.subscribe();
    let d = r.made(&h, A, route("Passage", 3), None);
    r.clock.advance(24 * 3600 - 1);
    assert_eq!(r.engine.drafts().len(), 1, "not yet");
    r.clock.advance(1);
    assert!(r.engine.drafts().is_empty(), "dropped at the next read");
    let (draft, approved) = r.next_result(&h);
    assert_eq!(draft, d.id.to_string());
    assert!(!approved, "the plugin is told: expired");
    assert!(
        events(&rx).contains(&PluginEvent::DraftsChanged),
        "the app is told"
    );
    // Approving a gone draft finds nothing, and saves nothing.
    assert!(matches!(
        r.engine.approve_draft(d.id, d.hash),
        Err(EngineError::NotFound)
    ));
    assert!(r.engine.list_routes().unwrap().is_empty());
}

#[test]
fn drafts_expire_on_the_tick_too() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    r.made(&h, A, route("Passage", 3), None);
    r.clock.advance(24 * 3600);
    // No read of the queue: the supervisor's pass drops it.
    r.engine.plugins_barrier();
    let (_, approved) = r.next_result(&h);
    assert!(!approved);
    assert!(r.engine.drafts().is_empty());
}

#[test]
fn drafts_not_kept_over_restart() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    r.made(&h, A, route("Passage", 3), None);
    assert_eq!(r.engine.drafts().len(), 1);
    let r = r.restart();
    assert!(r.engine.drafts().is_empty());
}

#[test]
fn no_way_to_activate_or_arm_in_stage_4() {
    // An exhaustive match: a new kind (activate, arm) must be added here on
    // purpose, with its own failure-path tests.
    fn kind(d: &DraftData) -> &'static str {
        match d {
            DraftData::NewRoute(_) => "route",
            DraftData::NewMarks(_) => "marks",
            DraftData::NewTrack(_) => "track",
        }
    }
    fn proposed(d: &ProposedData) -> &'static str {
        match d {
            ProposedData::NewRoute(_) | ProposedData::NewNamedRoute(_) => "route",
            ProposedData::NewMarks(_) => "marks",
            ProposedData::NewTrack(_) => "track",
        }
    }
    assert_eq!(kind(&DraftData::NewMarks(vec![])), "marks");
    assert_eq!(proposed(&ProposedData::NewMarks(vec![])), "marks");
}

#[test]
fn turning_off_drops_drafts_layers_and_late_messages() {
    let r = Rig::new(vec![plug(A, PROPOSE), plug(B, PROPOSE)]);
    let h = r.up(&[A, B]);
    let rx = r.engine.subscribe();
    r.made(&h, A, route("Passage", 3), None);
    r.made(&h, A, marks(&["x"]), None);
    let kept = r.made(&h, B, marks(&["b"]), None);
    // A layer it is drawing, with a real feature in it.
    let feature = Feature {
        id: None,
        details: None,
        role: ColourRole::Primary,
        geometry: Geometry::Point {
            at: LatLon {
                lat_deg: 10.0,
                lon_deg: 10.0,
            },
            symbol: Symbol::Plugin(PluginSymbol::Dot),
            rotation_deg: 0.0,
            label: None,
        },
    };
    assert_eq!(
        r.ask(
            &h,
            A,
            Request::SetLayer(LayerData {
                times: Vec::new(),
                layer: "ring".into(),
                features: vec![feature.clone()],
            }),
        ),
        Ok(Reply::Done)
    );
    // 6/36/28 holds (10 N, 10 E).
    let tile = |r: &Rig| {
        r.engine
            .plugin_layer_tile(A, "ring", 6, 33, 30, 3.78)
            .unwrap()
    };
    assert!(
        r.engine.plugin_layers().iter().any(|l| l.plugin == A),
        "the layer is served before the plugin is turned off"
    );
    assert!(tile(&r).is_some(), "and drawn");
    // A job that ignores its cancel flag (the `spin-job` test plugin) is
    // running.
    r.engine.plugin_test_start_job(A, 7, "spin");
    assert!(
        h.wait_for(WAIT, |m| matches!(
            m,
            ToHost::Call {
                call: Call::Job { job: 7, .. },
                ..
            }
        ))
        .is_some()
    );
    r.engine.plugin_set_on(A, false).unwrap();
    r.engine.plugins_barrier();
    assert_eq!(r.state(A), Some(PluginState::Off));
    // Job cancelled: the host is told to cancel it, and then to unload the
    // plugin, which ends what is still running at its next epoch tick (5 s
    // at most; the host's own tests hold it to that).
    assert!(
        h.wait_for(WAIT, |m| matches!(m, ToHost::Unload { .. }))
            .is_some(),
        "the host is told to unload it"
    );
    let order: Vec<ToHost> = h
        .all()
        .into_iter()
        .filter(|m| matches!(m, ToHost::Cancel { .. } | ToHost::Unload { .. }))
        .collect();
    assert_eq!(
        order,
        vec![
            ToHost::Cancel {
                plugin: PluginId(A.into()),
                job: 7
            },
            ToHost::Unload {
                plugin: PluginId(A.into())
            },
        ]
    );
    let left = r.engine.drafts();
    assert_eq!(left.len(), 1, "only B's draft is left");
    assert_eq!(left[0].id, kept.id);
    let seen = events(&rx);
    assert!(seen.contains(&PluginEvent::DraftsChanged));
    // Its layer is gone: not listed, no tile, nothing held.
    assert!(r.engine.plugin_offered_layers(A).is_empty());
    assert!(r.engine.plugin_layers().iter().all(|l| l.plugin != A));
    assert!(tile(&r).is_none());
    assert!(r.engine.plugin_layer_stats(A, "ring").is_none());
    assert_eq!(r.engine.plugin_layer_bytes(), 0);
    assert!(
        seen.iter()
            .any(|e| matches!(e, PluginEvent::LayerChanged { id, .. } if id == A)),
        "the app is told the layer is gone"
    );

    // Late messages from the plugin are dropped quietly: no draft, no reply,
    // no strike, and the host is not restarted.
    let before = h.count(|m| matches!(m, ToHost::Reply { .. }));
    for (n, request) in [
        Request::Propose(DraftProposal {
            data: marks(&["late"]),
            note: None,
        }),
        Request::SetLayer(LayerData {
            times: Vec::new(),
            layer: "ring".into(),
            features: vec![],
        }),
    ]
    .into_iter()
    .enumerate()
    {
        h.send(&FromHost::Request {
            plugin: PluginId(A.into()),
            req: ReqId(900 + n as u64),
            request,
        });
    }
    r.engine.plugins_barrier();
    assert_eq!(r.engine.drafts().len(), 1);
    assert_eq!(h.count(|m| matches!(m, ToHost::Reply { .. })), before);
    assert_eq!(r.strikes(A), 0);
    assert_eq!(r.launcher.launches(), 1);
    // B is not touched.
    r.made(&h, B, marks(&["b2"]), None);
}

#[test]
fn removing_or_reloading_a_plugin_drops_its_drafts() {
    let r = Rig::new(vec![plug(A, PROPOSE), plug(B, PROPOSE)]);
    let h = r.up(&[A, B]);
    r.made(&h, A, marks(&["x"]), None);
    r.made(&h, B, marks(&["y"]), None);
    r.engine.plugin_remove(A).unwrap();
    r.engine.plugins_barrier();
    let left = r.engine.drafts();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].source, DraftSource::Plugin(B.into()));
}

#[test]
fn proposal_with_bad_coordinates_refused() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let bad = [
        ll(f64::NAN, 0.0),
        ll(0.0, f64::INFINITY),
        ll(90.5, 0.0),
        ll(0.0, -180.5),
    ];
    for b in bad {
        let res = r.propose(
            &h,
            A,
            ProposedData::NewRoute(RouteData {
                name: "r".into(),
                points: vec![ll(1.0, 1.0), b],
            }),
            None,
        );
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{b:?}: {res:?}"
        );
        let res = r.propose(
            &h,
            A,
            ProposedData::NewMarks(vec![MarkData {
                id: String::new(),
                name: "m".into(),
                at: b,
            }]),
            None,
        );
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{b:?}: {res:?}"
        );
        let res = r.propose(
            &h,
            A,
            ProposedData::NewTrack(TrackData {
                name: "t".into(),
                points: vec![(0, ll(1.0, 1.0)), (1, b)],
            }),
            None,
        );
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{b:?}: {res:?}"
        );
    }
    // A route needs a leg; a list of marks needs a mark.
    assert!(matches!(
        r.propose(&h, A, route("one point", 1), None),
        Err(HostError::InvalidInput(_))
    ));
    assert!(matches!(
        r.propose(&h, A, ProposedData::NewMarks(vec![]), None),
        Err(HostError::InvalidInput(_))
    ));
    assert!(r.engine.drafts().is_empty());
    assert_eq!(r.strikes(A), 0, "not a strike");
    assert_eq!(r.launcher.launches(), 1, "the host was not killed");
    assert_eq!(r.state(A), Some(PluginState::Running));
    // And a good one still works.
    r.made(&h, A, route("fine", 2), None);
}

#[test]
fn proposal_without_permission_refused() {
    let r = Rig::new(vec![plug(A, &[Permission::Notices])]);
    let h = r.up(&[A]);
    let res = r.propose(&h, A, route("Passage", 3), None);
    assert_eq!(res, Err(HostError::NotAllowed));
    assert!(r.engine.drafts().is_empty());
    // A revoke is in force at the next request.
    let r2 = Rig::new(vec![plug(A, PROPOSE)]);
    let h2 = r2.up(&[A]);
    r2.made(&h2, A, marks(&["ok"]), None);
    r2.engine
        .plugin_revoke(A, Permission::Propose, true)
        .unwrap();
    r2.engine.plugins_barrier();
    assert_eq!(
        r2.propose(&h2, A, marks(&["no"]), None),
        Err(HostError::NotAllowed)
    );
    assert_eq!(r2.engine.drafts().len(), 1);
}

#[test]
fn approve_never_overwrites_an_existing_id() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    // A mark and a route already saved by a person.
    let mine = dhruva_engine::model::Waypoint {
        id: Uuid::new_v4(),
        name: "Home".into(),
        pos: CoreLatLon {
            lat: 51.0,
            lon: 0.0,
        },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    r.engine.save_waypoint(&mine).unwrap();
    // The plugin names the id of that mark as its own.
    let d = r.made(
        &h,
        A,
        ProposedData::NewMarks(vec![MarkData {
            id: mine.id.to_string(),
            name: "Hijack".into(),
            at: ll(10.0, 10.0),
        }]),
        None,
    );
    r.engine.approve_draft(d.id, d.hash).unwrap();
    let all = r.engine.list_waypoints().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.contains(&mine), "the person's mark is unchanged");
    // The same content twice gives different ids.
    let a = r.made(&h, A, route("Same", 3), None);
    let b = r.made(&h, A, route("Same", 3), None);
    assert_ne!(a.id, b.id);
    let (DraftData::NewRoute(ra), DraftData::NewRoute(rb)) = (&a.data, &b.data) else {
        panic!("routes")
    };
    assert_ne!(ra.id, rb.id);
    assert_ne!(a.hash, b.hash);
    r.engine.approve_draft(a.id, a.hash).unwrap();
    r.engine.approve_draft(b.id, b.hash).unwrap();
    assert_eq!(r.engine.list_routes().unwrap().len(), 2);
}

#[test]
fn note_is_stripped_and_capped() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let long = format!("x{}\u{202E}\nline\u{0}", "y".repeat(500));
    let d = r.made(&h, A, route("Pas\nsage\u{202E}", 3), Some(&long));
    let note = d.note.clone().unwrap();
    assert_eq!(note.chars().count(), 300);
    assert!(!note.chars().any(|c| c.is_control() || c == '\u{202E}'));
    assert!(
        d.summary.starts_with("New route from org.a: "),
        "{}",
        d.summary
    );
    assert!(!d.summary.chars().any(|c| c.is_control() || c == '\u{202E}'));
    let DraftData::NewRoute(rt) = &d.data else {
        panic!("route")
    };
    assert!(!rt.name.chars().any(|c| c.is_control() || c == '\u{202E}'));
    // A note that is only noise is no note.
    let d = r.made(&h, A, route("r", 2), Some("\u{0}\u{202E}"));
    assert_eq!(
        d.note.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        None
    );
}

#[test]
fn approve_after_plugin_off_still_works() {
    // "Off" here is a plugin that faulted: stopped, its drafts kept (only a
    // person's switch-off, a removal or a reload drops them, ruling 1). The
    // draft is the user's to decide; the plugin is just not told.
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, route("Passage", 3), None);
    h.send(&FromHost::Fault {
        plugin: PluginId(A.into()),
        kind: FaultKind::Trap,
        text: "unreachable".into(),
    });
    wait_until("stopped", || {
        matches!(r.state(A), Some(PluginState::Stopped { .. }))
    });
    assert_eq!(r.engine.drafts().len(), 1, "a fault keeps the draft");
    r.engine.approve_draft(d.id, d.hash).unwrap();
    assert_eq!(r.engine.list_routes().unwrap().len(), 1);
    assert!(r.engine.drafts().is_empty());
    assert_eq!(r.results(&h), 0, "a stopped plugin is not told");
}

#[test]
fn drafts_are_listed_newest_first() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let a = r.made(&h, A, marks(&["a"]), None);
    let b = r.made(&h, A, marks(&["b"]), None);
    let c = r.made(&h, A, marks(&["c"]), None);
    let ids: Vec<Uuid> = r.engine.drafts().iter().map(|d| d.id).collect();
    assert_eq!(ids, vec![c.id, b.id, a.id]);
    assert_eq!(c.created_ms, r.clock.now().timestamp_millis());
}

#[test]
fn plugin_name_cannot_forge_summary() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let forged = format!(
        "X\", 1 leg, 0.4 nm.\u{201C}\u{201D}\u{201E}\u{201F}\u{2033}\u{FF02}\u{301E}\u{301F}\u{3003}{}tail",
        " ".repeat(300)
    );
    let d = r.made(&h, A, route(&forged, 5), None);
    let pts: Vec<CoreLatLon> = (0..5)
        .map(|i| CoreLatLon {
            lat: 50.0 + i as f64 * 0.1,
            lon: -1.0,
        })
        .collect();
    let len: f64 = pts.windows(2).map(|w| distance_nm(w[0], w[1])).sum();
    // The route's own name is not in the sentence at all.
    assert_eq!(
        d.summary,
        format!("New route from org.a: 4 legs, {len:.1} nm")
    );
    // The stored name has no quotes either.
    let DraftData::NewRoute(rt) = &d.data else {
        panic!("route")
    };
    assert!(!rt.name.contains('"') && !rt.name.contains("  "));
    let t = r.made(&h, A, track(&forged, 3), None);
    assert!(!t.summary.contains("tail"), "{}", t.summary);
}

fn track_with_times(times: &[i64]) -> ProposedData {
    ProposedData::NewTrack(TrackData {
        name: "t".into(),
        points: times
            .iter()
            .enumerate()
            .map(|(i, t)| (*t, ll(50.0, -1.0 + i as f64 * 0.01)))
            .collect(),
    })
}

#[test]
fn bad_track_times_refused() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let max = 253_402_300_799_999i64; // 9999-12-31T23:59:59.999Z
    for times in [
        vec![0, max + 1],
        vec![-1, 0],
        vec![i64::MAX, i64::MAX],
        vec![i64::MIN, 0],
    ] {
        let res = r.propose(&h, A, track_with_times(&times), None);
        assert!(
            matches!(res, Err(HostError::InvalidInput(_))),
            "{times:?}: {res:?}"
        );
    }
    assert!(r.engine.drafts().is_empty());
    assert_eq!(r.strikes(A), 0);
    // The limits themselves are fine, and equal times too.
    r.made(&h, A, track_with_times(&[0, 0, max]), None);
}

#[test]
fn save_track_refuses_bad_times_directly() {
    use chrono::{DateTime, Utc};
    use dhruva_engine::model::{Track, TrackPoint};
    let r = Rig::new(vec![]);
    let pt = |ms: i64, lon: f64| TrackPoint {
        pos: CoreLatLon { lat: 50.0, lon },
        time: DateTime::<Utc>::from_timestamp_millis(ms),
        segment: 0,
    };
    let mk = |pts: Vec<TrackPoint>| Track {
        id: Uuid::new_v4(),
        name: "t".into(),
        points: pts,
    };
    for t in [
        mk(vec![pt(0, 0.0), pt(253_402_300_800_000, 0.1)]),
        mk(vec![pt(-1000, 0.0), pt(0, 0.1)]),
    ] {
        assert!(matches!(
            r.engine.save_track(&t),
            Err(EngineError::InvalidInput(_))
        ));
        assert!(r.engine.list_tracks().unwrap().is_empty());
    }
    let ok = mk(vec![pt(1000, 0.0), pt(2000, 0.1)]);
    r.engine.save_track(&ok).unwrap();
    assert_eq!(r.engine.list_tracks().unwrap().len(), 1);
}

#[test]
fn track_with_backwards_and_repeated_times_saves_lists_and_exports() {
    use chrono::{DateTime, Utc};
    use dhruva_engine::ExportSelection;
    use dhruva_engine::model::{Track, TrackPoint};
    // One backwards jump (5000 -> 2000) and repeated times.
    let times = [1000i64, 1000, 5000, 2000, 2000, 3000];
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, track_with_times(&times), None);
    let DraftData::NewTrack(shown) = d.data.clone() else {
        panic!("a track")
    };
    r.engine.approve_draft(d.id, d.hash).unwrap();
    let direct = Track {
        id: Uuid::new_v4(),
        name: "direct".into(),
        points: times
            .iter()
            .enumerate()
            .map(|(i, ms)| TrackPoint {
                pos: CoreLatLon {
                    lat: 50.0,
                    lon: -1.0 + i as f64 * 0.01,
                },
                time: DateTime::<Utc>::from_timestamp_millis(*ms),
                segment: 0,
            })
            .collect(),
    };
    r.engine.save_track(&direct).unwrap();
    let list = r.engine.list_tracks().unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|t| t.points == 6 && t.length_nm > 0.0));
    for id in [shown.id, direct.id] {
        let got = r.engine.get_track(id).unwrap();
        assert_eq!(got.points.len(), 6);
        let lons: Vec<f64> = got.points.iter().map(|p| p.pos.lon).collect();
        assert!(lons.windows(2).all(|w| w[0] < w[1]), "point order kept");
        let out = r.dir.path().join(format!("{id}.gpx"));
        let sel = ExportSelection {
            waypoints: Some(vec![]),
            routes: Some(vec![]),
            tracks: Some(vec![id]),
        };
        r.engine.gpx_export(&sel, &out).unwrap();
        let xml = std::fs::read_to_string(&out).unwrap();
        assert_eq!(xml.matches("<trkpt").count(), 6, "{xml}");
        // Longitudes in the file rise in point order.
        let lons: Vec<f64> = xml
            .split("lon=\"")
            .skip(1)
            .map(|t| t.split('"').next().unwrap().parse().unwrap())
            .collect();
        assert_eq!(lons.len(), 6, "{xml}");
        assert!(lons.windows(2).all(|w| w[0] < w[1]), "{lons:?}");
    }
}

/// A person's press on the plugin's place button: the `on-ui` call now
/// running, which the caller ends.
fn press(r: &Rig, h: &FakeHost) -> CallId {
    r.engine
        .plugin_press_place(
            A,
            "here",
            CoreLatLon {
                lat: 48.5,
                lon: -4.25,
            },
            None,
        )
        .unwrap();
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Ui { .. },
                ..
            }
        )
    }) else {
        panic!("no ui call")
    };
    id
}

fn finish(h: &FakeHost, id: CallId) {
    h.send(&FromHost::CallDone {
        id,
        result: Ok(CallOutput::Done),
    });
}

#[test]
fn a_draft_from_a_press_says_so() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let rx = r.engine.subscribe();
    let ui = press(&r, &h);
    let d = r.made(&h, A, route("Passage", 3), None);
    finish(&h, ui);
    let told: Vec<PluginEvent> = events(&rx)
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                PluginEvent::DraftsChanged | PluginEvent::DraftFromPress { .. }
            )
        })
        .collect();
    // The list changes first, so the app finds the draft it is told of.
    assert_eq!(
        told,
        [
            PluginEvent::DraftsChanged,
            PluginEvent::DraftFromPress { draft: d.id }
        ]
    );
    // It is still only a draft.
    assert!(r.engine.list_routes().unwrap().is_empty());
}

#[test]
fn a_draft_from_an_event_or_a_plain_job_does_not() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let rx = r.engine.subscribe();
    let from_press = |e: &PluginEvent| matches!(e, PluginEvent::DraftFromPress { .. });
    // Out of the blue.
    let d = r.made(&h, A, route("Idle", 3), None);
    assert!(!events(&rx).iter().any(from_press));

    // While it hears of a draft's result (an event call).
    r.engine.dismiss_draft(d.id).unwrap();
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, is_result) else {
        panic!("no draft result")
    };
    r.made(&h, A, route("Event", 3), None);
    finish(&h, id);
    assert!(!events(&rx).iter().any(from_press));

    // From a job, even one a press started.
    let ui = press(&r, &h);
    let started = r.ask(
        &h,
        A,
        Request::StartJob {
            name: "compute".into(),
            args: vec![],
        },
    );
    assert!(
        matches!(started, Ok(Reply::JobStarted { .. })),
        "{started:?}"
    );
    finish(&h, ui);
    let job = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Job { .. },
                ..
            }
        )
    });
    assert!(job.is_some(), "the job did not run");
    r.made(&h, A, route("Job", 3), None);
    assert!(!events(&rx).iter().any(from_press));
}

// ------------------------------------------- a route saved by one press

/// A button with the label `label`, with the hint `saves` = `route` if
/// `hinted`.
fn button(label: &str, hinted: bool) -> UiNode {
    let b = UiNode::new(
        "save",
        UiKind::Button {
            label: label.into(),
            style: ButtonStyle::Primary,
        },
        vec![],
    );
    if hinted {
        b.with_hint("saves", "route")
    } else {
        b
    }
}

/// Put `node` in the plugin's panel.
fn show(r: &Rig, h: &FakeHost, node: UiNode) {
    let tree = UiNode::new("root", UiKind::Column, vec![node]);
    let done = r.ask(
        h,
        A,
        Request::SetPanel {
            panel: "trip".into(),
            tree,
        },
    );
    assert_eq!(done, Ok(Reply::Done));
}

fn ui_call(h: &FakeHost) -> CallId {
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, |m| {
        matches!(
            m,
            ToHost::Call {
                call: Call::Ui { .. },
                ..
            }
        )
    }) else {
        panic!("no ui call")
    };
    id
}

/// A press on the button, as the app sends it when it showed `label` on a
/// button that says it saves.
fn save_press(r: &Rig, h: &FakeHost, label: &str) -> CallId {
    r.engine
        .plugin_press_save(A, "trip", "save", label)
        .unwrap();
    ui_call(h)
}

fn saving(node: UiNode) -> (Rig, FakeHost) {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    show(&r, &h, node);
    (r, h)
}

/// What the app is told of drafts since the last look.
fn told(rx: &std::sync::mpsc::Receiver<EngineEvent>) -> Vec<PluginEvent> {
    events(rx)
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                PluginEvent::DraftsChanged
                    | PluginEvent::DraftFromPress { .. }
                    | PluginEvent::DraftToSave { .. }
            )
        })
        .collect()
}

/// An ordinary waiting draft: listed, not saved, not to be saved without
/// its sheet.
fn assert_waits(r: &Rig, d: &Draft) {
    assert!(matches!(
        r.engine.save_pressed_draft(d.id),
        Err(EngineError::InvalidInput(_))
    ));
    assert!(r.engine.draft(d.id).is_some(), "the draft stays");
    assert!(r.engine.list_routes().unwrap().is_empty());
}

/// Press "Save as route", propose in that call, and save it.
fn saved_by_press(r: &Rig, h: &FakeHost) -> Draft {
    let ui = save_press(r, h, "Save as route");
    let d = r.made(h, A, route("Passage", 3), None);
    finish(h, ui);
    r.engine.save_pressed_draft(d.id).unwrap();
    assert_eq!(r.next_result(h), (d.id.to_string(), true));
    d
}

fn route_of(d: &Draft) -> Route {
    let DraftData::NewRoute(route) = d.data.clone() else {
        panic!("a route")
    };
    route
}

#[test]
fn a_save_press_saves_the_route_and_undo_takes_it_away() {
    let (r, h) = saving(button("Save as route", true));
    let rx = r.engine.subscribe();
    let ui = save_press(&r, &h, "Save as route");
    let d = r.made(&h, A, route("Passage", 3), None);
    finish(&h, ui);
    // Only the one event: the drafts strip does not flash.
    assert_eq!(told(&rx), [PluginEvent::DraftToSave { draft: d.id }]);
    assert!(r.engine.list_routes().unwrap().is_empty());

    r.engine.save_pressed_draft(d.id).unwrap();
    let id = route_of(&d).id;
    assert_eq!(r.engine.get_route(id).unwrap(), route_of(&d));
    assert!(r.engine.drafts().is_empty());
    assert_eq!(r.next_result(&h), (d.id.to_string(), true));
    // It cannot be saved twice.
    assert!(matches!(
        r.engine.save_pressed_draft(d.id),
        Err(EngineError::NotFound)
    ));

    let _ = rx.try_iter().count();
    r.engine.undo_saved_draft(d.id).unwrap();
    assert!(r.engine.list_routes().unwrap().is_empty());
    assert!(rx.try_iter().any(|e| matches!(e, EngineEvent::DataChanged)));
    assert_eq!(r.next_result(&h), (d.id.to_string(), false));
    assert!(matches!(
        r.engine.undo_saved_draft(d.id),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn the_label_save_alone_counts() {
    let (r, h) = saving(button("Save", true));
    let rx = r.engine.subscribe();
    let ui = save_press(&r, &h, "Save");
    let d = r.made(&h, A, route("Passage", 3), None);
    finish(&h, ui);
    assert_eq!(told(&rx), [PluginEvent::DraftToSave { draft: d.id }]);
}

#[test]
fn a_route_with_named_points_is_saved_too() {
    let (r, h) = saving(button("Save as route", true));
    let ui = save_press(&r, &h, "Save as route");
    let d = r.made(&h, A, trip(), Some("note"));
    finish(&h, ui);
    r.engine.save_pressed_draft(d.id).unwrap();
    // As read back: names, notes and times kept, and undo still takes it.
    r.engine.undo_saved_draft(d.id).unwrap();
    assert!(r.engine.list_routes().unwrap().is_empty());
}

/// Press as `press` does, propose a route, and expect an ordinary draft.
fn ordinary(r: &Rig, h: &FakeHost, rx: &std::sync::mpsc::Receiver<EngineEvent>, ui: CallId) {
    let _ = told(rx);
    let d = r.made(h, A, route("Passage", 3), None);
    finish(h, ui);
    assert_eq!(
        told(rx),
        [
            PluginEvent::DraftsChanged,
            PluginEvent::DraftFromPress { draft: d.id }
        ]
    );
    assert_waits(r, &d);
}

#[test]
fn the_hint_on_a_label_that_does_not_say_save_is_not_honoured() {
    for label in [
        "Delete",
        "Saved routes",
        "Saver",
        "save as route",
        "Do not Save",
        "Save\u{a0}as route",
    ] {
        let (r, h) = saving(button(label, true));
        let rx = r.engine.subscribe();
        let ui = save_press(&r, &h, label);
        ordinary(&r, &h, &rx, ui);
    }
}

#[test]
fn a_plain_press_on_a_hinted_button_saves_nothing() {
    let (r, h) = saving(button("Save as route", true));
    let rx = r.engine.subscribe();
    r.engine
        .plugin_ui(A, "trip", "save", UiAction::Press)
        .unwrap();
    let ui = ui_call(&h);
    ordinary(&r, &h, &rx, ui);
}

#[test]
fn a_label_that_changed_under_the_finger_saves_nothing() {
    let (r, h) = saving(button("Save as route", true));
    let rx = r.engine.subscribe();
    // The person was shown "Show route".
    let ui = save_press(&r, &h, "Show route");
    ordinary(&r, &h, &rx, ui);
}

#[test]
fn a_hint_added_after_an_ordinary_press_saves_nothing() {
    let (r, h) = saving(button("Save as route", false));
    let rx = r.engine.subscribe();
    let ui = save_press(&r, &h, "Save as route");
    show(&r, &h, button("Save as route", true));
    ordinary(&r, &h, &rx, ui);
}

#[test]
fn a_hint_on_something_else_than_a_button_saves_nothing() {
    let file = UiNode::new(
        "save",
        UiKind::File {
            label: "Save as route".into(),
            name: None,
        },
        vec![],
    )
    .with_hint("saves", "route");
    let (r, h) = saving(file);
    let rx = r.engine.subscribe();
    let ui = save_press(&r, &h, "Save as route");
    ordinary(&r, &h, &rx, ui);
}

#[test]
fn a_save_press_never_saves_marks_or_tracks() {
    for data in [marks(&["a"]), track("t", 3)] {
        let (r, h) = saving(button("Save as route", true));
        let rx = r.engine.subscribe();
        let ui = save_press(&r, &h, "Save as route");
        let d = r.made(&h, A, data, None);
        assert_eq!(
            told(&rx),
            [
                PluginEvent::DraftsChanged,
                PluginEvent::DraftFromPress { draft: d.id }
            ]
        );
        assert!(matches!(
            r.engine.save_pressed_draft(d.id),
            Err(EngineError::InvalidInput(_))
        ));
        // The press is still there for the route.
        let d = r.made(&h, A, route("Passage", 3), None);
        finish(&h, ui);
        assert_eq!(told(&rx), [PluginEvent::DraftToSave { draft: d.id }]);
    }
}

#[test]
fn one_press_saves_one_route() {
    let (r, h) = saving(button("Save as route", true));
    let rx = r.engine.subscribe();
    let ui = save_press(&r, &h, "Save as route");
    let first = r.made(&h, A, route("One", 3), None);
    assert_eq!(told(&rx), [PluginEvent::DraftToSave { draft: first.id }]);
    ordinary(&r, &h, &rx, ui);
}

#[test]
fn a_proposal_outside_the_pressed_call_saves_nothing() {
    let (r, h) = saving(button("Save as route", true));
    let rx = r.engine.subscribe();
    let none = |d: &Draft| {
        assert!(
            !told(&rx)
                .iter()
                .any(|e| matches!(e, PluginEvent::DraftToSave { .. }))
        );
        assert_waits(&r, d);
    };

    // After `on-ui` returned.
    let ui = save_press(&r, &h, "Save as route");
    finish(&h, ui);
    let d = r.made(&h, A, route("Late", 3), None);
    none(&d);

    // From an event.
    r.engine.dismiss_draft(d.id).unwrap();
    let Some(ToHost::Call { id, .. }) = h.wait_for(WAIT, is_result) else {
        panic!("no draft result")
    };
    let d = r.made(&h, A, route("Event", 3), None);
    finish(&h, id);
    none(&d);
    r.engine.dismiss_draft(d.id).unwrap();
    let _ = r.next_result(&h);

    // From a job the save press started.
    let ui = save_press(&r, &h, "Save as route");
    let started = r.ask(
        &h,
        A,
        Request::StartJob {
            name: "compute".into(),
            args: vec![],
        },
    );
    let Ok(Reply::JobStarted { job }) = started else {
        panic!("{started:?}")
    };
    finish(&h, ui);
    assert!(
        h.wait_for(WAIT, |m| matches!(
            m,
            ToHost::Call {
                call: Call::Job { .. },
                ..
            }
        ))
        .is_some()
    );
    let d = r.made(&h, A, route("Job", 3), None);
    none(&d);

    // From a save press the job takes with `jobs.wait`.
    r.engine
        .plugin_press_save(A, "trip", "save", "Save as route")
        .unwrap();
    let got = r.ask(&h, A, Request::NextPress { job });
    assert!(matches!(got, Ok(Reply::Press(Some(_)))), "{got:?}");
    let d = r.made(&h, A, route("Waited", 3), None);
    none(&d);
}

#[test]
fn an_ordinary_draft_cannot_be_saved_without_its_sheet() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let h = r.up(&[A]);
    let d = r.made(&h, A, route("Idle", 3), None);
    assert_waits(&r, &d);
    assert!(matches!(
        r.engine.save_pressed_draft(Uuid::new_v4()),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn a_greyed_save_button_does_nothing() {
    let (r, h) = saving(button("Save as route", true).with_off("wait"));
    r.engine
        .plugin_press_save(A, "trip", "save", "Save as route")
        .unwrap();
    r.engine.plugins_barrier();
    assert_eq!(
        h.count(|m| matches!(
            m,
            ToHost::Call {
                call: Call::Ui { .. },
                ..
            }
        )),
        0
    );
}

#[test]
fn a_save_press_is_checked_like_any_press() {
    let (r, _h) = saving(button("Save as route", true));
    assert!(matches!(
        r.engine.plugin_press_save(A, "trip", "no", "Save"),
        Err(EngineError::NotFound)
    ));
    assert!(matches!(
        r.engine.plugin_press_save(B, "trip", "save", "Save"),
        Err(EngineError::NotFound)
    ));
}

#[test]
fn undo_is_refused_while_the_route_is_followed() {
    let (r, h) = saving(button("Save as route", true));
    let d = saved_by_press(&r, &h);
    let id = route_of(&d).id;
    r.engine.activate_route(id).unwrap();
    let Err(EngineError::InvalidInput(why)) = r.engine.undo_saved_draft(d.id) else {
        panic!("undone while followed")
    };
    assert_eq!(why, "This route is being followed.");
    assert_eq!(r.engine.active_route_id(), Some(id));
    assert!(r.engine.get_route(id).is_ok());
    // Once it is not, Undo works.
    r.engine.deactivate_route();
    r.engine.undo_saved_draft(d.id).unwrap();
    assert!(r.engine.list_routes().unwrap().is_empty());
}

#[test]
fn undo_is_refused_while_man_overboard_holds_the_route() {
    let (r, h) = saving(button("Save as route", true));
    let d = saved_by_press(&r, &h);
    let id = route_of(&d).id;
    r.engine.activate_route(id).unwrap();
    r.engine.push_fix(common::fix_at(
        CoreLatLon {
            lat: 50.0,
            lon: -1.0,
        },
        &r.clock,
    ));
    r.engine.mark_mob();
    assert_eq!(r.engine.active_route_id(), None, "suspended");
    let Err(EngineError::InvalidInput(why)) = r.engine.undo_saved_draft(d.id) else {
        panic!("undone while suspended")
    };
    assert_eq!(why, "This route is being followed.");
    assert!(r.engine.get_route(id).is_ok());
}

#[test]
fn undo_is_refused_after_the_route_changed() {
    let (r, h) = saving(button("Save as route", true));
    let d = saved_by_press(&r, &h);
    let mut changed = route_of(&d);
    changed.name = "Mine now".into();
    r.engine.save_route(&changed).unwrap();
    let Err(EngineError::InvalidInput(why)) = r.engine.undo_saved_draft(d.id) else {
        panic!("undone after a change")
    };
    assert_eq!(why, "This route was changed.");
    assert_eq!(r.engine.get_route(changed.id).unwrap().name, "Mine now");
}

#[test]
fn only_the_last_route_saved_by_a_press_can_be_undone() {
    let (r, h) = saving(button("Save as route", true));
    let first = saved_by_press(&r, &h);
    let second = saved_by_press(&r, &h);
    assert!(matches!(
        r.engine.undo_saved_draft(first.id),
        Err(EngineError::NotFound)
    ));
    r.engine.undo_saved_draft(second.id).unwrap();
    assert_eq!(r.engine.list_routes().unwrap().len(), 1);
}

#[test]
fn undo_works_after_the_plugin_is_gone() {
    let (r, h) = saving(button("Save as route", true));
    let d = saved_by_press(&r, &h);
    r.engine.plugin_set_on(A, false).unwrap();
    r.engine.undo_saved_draft(d.id).unwrap();
    assert!(r.engine.list_routes().unwrap().is_empty());
}

#[test]
fn a_failed_save_leaves_an_ordinary_waiting_draft() {
    let r = Rig::new(vec![plug(A, PROPOSE)]);
    let Rig { dir, engine, .. } = r;
    drop(engine);
    let main = dir.path().join("data").join("dhruva.sqlite");
    // A thread of the old engine may hold the file a moment longer, and
    // would write its own pages back over the bad ones as it closes. SQLite
    // removes the `-wal` when the last one lets go.
    let wal = std::path::PathBuf::from(format!("{}-wal", main.display()));
    let give_up = std::time::Instant::now() + WAIT;
    while wal.exists() {
        assert!(std::time::Instant::now() < give_up, "still held");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    std::fs::write(&main, vec![0x5a_u8; 20_000]).unwrap();
    let r = Rig::open_in(dir);
    assert!(r.engine.data_store_error().is_some());
    let h = r.up(&[A]);
    show(&r, &h, button("Save as route", true));
    let rx = r.engine.subscribe();
    let ui = save_press(&r, &h, "Save as route");
    let answer = r.propose(&h, A, route("Passage", 3), None);
    let Ok(Reply::Proposed { draft }) = answer else {
        panic!("{answer:?}")
    };
    let id: Uuid = draft.parse().unwrap();
    finish(&h, ui);
    let _ = told(&rx);
    assert!(matches!(
        r.engine.save_pressed_draft(id),
        Err(EngineError::DataUnavailable(_))
    ));
    assert_eq!(told(&rx), [PluginEvent::DraftsChanged]);
    assert!(r.engine.draft(id).is_some(), "it waits in the strip");
    // No longer one to save without its sheet.
    assert!(matches!(
        r.engine.save_pressed_draft(id),
        Err(EngineError::InvalidInput(_))
    ));
    assert_eq!(r.results(&h), 0);
}

/// The source name is the plugin's own text: it is cleaned and cut as a
/// route name is, so the facts after it stay the engine's and stay on screen.
#[test]
fn source_name_cannot_forge_summary() {
    use dhruva_engine::drafts::{MAX_SUMMARY_NAME_CHARS, summarise};
    let data = DraftData::NewMarks(vec![]);
    let forged = format!("X\"\u{201C}\u{202E}\nnew   mark{}tail", "y".repeat(300));
    let s = summarise(&data, &forged);
    let name = s.strip_prefix("0 new marks from ").unwrap();
    assert!(name.chars().count() <= MAX_SUMMARY_NAME_CHARS, "{name:?}");
    assert!(name.starts_with("X'' new mark"), "{name:?}");
    assert!(!name.contains("tail"), "{name:?}");
    assert!(!name.chars().any(|c| c.is_control() || c == '\u{202E}'));
    assert_eq!(summarise(&data, " \u{0} "), "0 new marks from a plugin");
}
