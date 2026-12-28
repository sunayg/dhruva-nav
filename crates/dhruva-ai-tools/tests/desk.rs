// SPDX-License-Identifier: GPL-3.0-or-later

//! The tool desk: every call goes through the gate.

#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dhruva_ai_tools::desk::{Call, Desk, DeskConfig, DeskHooks};
use dhruva_ai_tools::gate::{Allow, AppGrant, AppKey, Grants, code};
use dhruva_ai_tools::look_ups::look_ups;
use dhruva_ai_tools::pairing::{PairingEvent, Window};
use dhruva_ai_tools::reader::{ReaderConfig, ReaderHooks};
use dhruva_ai_tools::tools::*;
use dhruva_core::LatLon;
use dhruva_engine::store::Store;
use dhruva_engine::{Engine, EngineConfig, Route, Waypoint};
use s57_writer::{CellSpec, write_cell};
use tempfile::TempDir;

const FIXED: &str = "Not connected. In Dhruva, open Settings › Connected apps.";
const SLOW: &str = "Still working. Ask again in a minute.";
const NAV: &str = "Check it on the chart. Not for primary navigation.";
const NAME: &str = "Test app";
const EVENT_WAIT: Duration = Duration::from_secs(10);
const ALL: Allow = Allow {
    routes: true,
    position: true,
};
const NONE: Allow = Allow {
    routes: false,
    position: false,
};

struct World {
    tmp: TempDir,
}

impl World {
    /// A computer where Dhruva has its data file.
    fn new() -> World {
        let w = World::bare();
        w.set_up_dhruva();
        w
    }

    /// Only the engine brings the data file to the version that is read.
    fn set_up_dhruva(&self) {
        let mut cfg = EngineConfig::new(self.data(), Vec::new());
        cfg.no_tick_thread = true;
        cfg.plugins_disabled = true;
        let e = Engine::open(cfg).unwrap();
        assert!(e.wait_for_data_open(EVENT_WAIT));
    }

    /// A computer without Dhruva's data file.
    fn bare() -> World {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("dhruva")).unwrap();
        fs::create_dir_all(tmp.path().join("charts")).unwrap();
        World { tmp }
    }

    fn data(&self) -> PathBuf {
        self.tmp.path().join("dhruva")
    }

    fn own(&self) -> PathBuf {
        self.tmp.path().join("own")
    }

    fn charts(&self) -> PathBuf {
        self.tmp.path().join("charts")
    }

    fn store(&self) -> Store {
        Store::open(&self.data().join("dhruva.sqlite")).unwrap()
    }

    fn config(&self) -> DeskConfig {
        DeskConfig {
            name: NAME.into(),
            dhruva_data: self.data(),
            reader: ReaderConfig {
                own_dir: self.own(),
                dhruva_data: Some(self.data()),
                charts: vec![self.charts()],
                tides: Vec::new(),
            },
        }
    }

    fn desk(&self) -> Desk {
        Desk::new(self.config()).unwrap()
    }

    fn desk_with(&self, hooks: DeskHooks) -> Desk {
        Desk::with_hooks(self.config(), hooks).unwrap()
    }

    fn hash(&self) -> String {
        AppKey::load_or_make(&self.own(), NAME).unwrap().sha256()
    }

    fn let_in(&self, allow: Allow) -> AppGrant {
        Grants::at(&self.data())
            .add(NAME, &self.hash(), allow)
            .unwrap()
    }

    fn save_route(&self, name: &str, points: usize, point_name: &str) -> Route {
        let route = Route {
            id: uuid::Uuid::new_v4(),
            name: name.into(),
            points: (0..points)
                .map(|i| Waypoint {
                    id: uuid::Uuid::new_v4(),
                    name: point_name.into(),
                    pos: LatLon {
                        lat: 40.0 + i as f64 * 1e-4,
                        lon: -73.95,
                    },
                    sym: None,
                    note: None,
                    created: None,
                    eta: None,
                })
                .collect(),
        };
        self.store().save_route(&route).unwrap();
        route
    }

    fn save_mark(&self, name: &str) {
        self.store()
            .save_waypoint(&Waypoint {
                id: uuid::Uuid::new_v4(),
                name: name.into(),
                pos: LatLon {
                    lat: 40.1234,
                    lon: -73.9876,
                },
                sym: None,
                note: None,
                created: None,
                eta: None,
            })
            .unwrap();
    }

    /// Whether the reader has opened anything.
    fn reader_opened(&self) -> bool {
        ["engine", "engine-2", "engine.lock"]
            .iter()
            .any(|n| self.own().join(n).exists())
    }
}

fn text(a: Answer) -> String {
    match a {
        Answer::Text(t) => t,
        Answer::Image { text, .. } => text,
    }
}

fn routes_call() -> Call {
    Call::Routes(RoutesArgs::default())
}

fn marks_call() -> Call {
    Call::Marks(MarksArgs::default())
}

fn find(name: &str) -> Call {
    Call::FindPlace(FindPlaceArgs {
        name: name.into(),
        near: None,
    })
}

fn chart_at_call(lat_deg: f64) -> Call {
    Call::ChartAt(ChartAtArgs {
        point: Point {
            lat_deg,
            lon_deg: -73.95,
        },
        radius_nm: None,
    })
}

fn every_call() -> Vec<Call> {
    let point = Point {
        lat_deg: 40.0,
        lon_deg: -73.95,
    };
    let route = RouteRef::Points(vec![point, point]);
    vec![
        find("x"),
        routes_call(),
        marks_call(),
        Call::Tracks(TracksArgs::default()),
        chart_at_call(40.0),
        Call::ChartImage(ChartImageArgs {
            centre: point,
            width_nm: 2.0,
            mode: None,
        }),
        Call::Tides(TidesArgs {
            point: Some(point),
            ..TidesArgs::default()
        }),
        Call::CheckRoute(CheckRouteArgs {
            route: route.clone(),
            min_depth_m: None,
            clearance_m: None,
        }),
        Call::RouteTimes(RouteTimesArgs {
            route,
            speed_kn: 5.0,
            start_utc: None,
        }),
    ]
}

#[test]
fn not_let_in_gets_the_fixed_text_and_no_reader_opens() {
    let w = World::new();
    let ran = Arc::new(AtomicUsize::new(0));
    let count = ran.clone();
    let desk = w.desk_with(DeskHooks {
        before_work: Some(Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        })),
        ..DeskHooks::default()
    });
    for call in every_call() {
        assert_eq!(text(desk.call(call)), FIXED);
    }
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    assert!(!w.reader_opened());
    assert!(!w.own().join("look-ups").exists());
}

fn request(events: &Receiver<PairingEvent>) -> (uuid::Uuid, String) {
    match events.recv_timeout(EVENT_WAIT).unwrap() {
        PairingEvent::Request { id, code, .. } => (id, code),
        PairingEvent::Closed => panic!("closed"),
    }
}

fn code_text(code: &str) -> String {
    format!("Check that Dhruva shows {code}, then tap Allow there and ask again.")
}

#[test]
fn code_then_allow_then_answer_also_with_dhruva_closed() {
    let w = World::new();
    write_cell(
        &w.charts().join("DH5TEST1.000"),
        CellSpec {
            depare_m: (10.0, 20.0),
            ..CellSpec::default()
        },
    );
    let desk = Arc::new(w.desk());
    // The same AI app, open a second time.
    let second = w.desk();
    let (tx, events) = channel();
    let window = Window::open(&w.data(), tx).unwrap();

    // Many calls at once: one request, and the same answer for all.
    let asking: Vec<_> = (0..8)
        .map(|_| {
            let desk = desk.clone();
            thread::spawn(move || text(desk.call(routes_call())))
        })
        .collect();
    let want = code_text(&code(&w.hash()));
    for t in asking {
        assert_eq!(t.join().unwrap(), want);
    }
    let (id, shown) = request(&events);
    assert_eq!(shown, code(&w.hash()));
    assert!(events.try_recv().is_err());
    assert!(!w.reader_opened());

    window.answer(id, Some(NONE)).unwrap();
    drop(window);

    let answer = text(desk.call(chart_at_call(40.02)));
    assert!(answer.contains("DH5TEST1"), "{answer}");
    assert!(answer.contains(NAV), "{answer}");
    assert!(w.reader_opened());
    // One yes does for both.
    let other = text(second.call(Call::RouteTimes(RouteTimesArgs {
        route: RouteRef::Points(vec![
            Point {
                lat_deg: 40.0,
                lon_deg: -73.95,
            },
            Point {
                lat_deg: 40.1,
                lon_deg: -73.95,
            },
        ]),
        speed_kn: 5.0,
        start_utc: None,
    })));
    assert!(other.contains(NAV), "{other}");
}

#[test]
fn shut_gate_and_refusal_give_the_fixed_text() {
    let w = World::new();
    let desk = w.desk();
    let (tx, events) = channel();
    let window = Window::open(&w.data(), tx).unwrap();
    assert_eq!(text(desk.call(routes_call())), code_text(&code(&w.hash())));
    let (id, _) = request(&events);
    window.answer(id, None).unwrap();
    assert_eq!(text(desk.call(routes_call())), FIXED);
}

#[test]
fn removed_halfway_through_a_call_gets_nothing() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    let app = w.let_in(ALL);
    let data = w.data();
    let desk = w.desk_with(DeskHooks {
        after_work: Some(Arc::new(move || {
            let _ = Grants::at(&data).remove(app.id);
        })),
        ..DeskHooks::default()
    });
    assert_eq!(text(desk.call(routes_call())), FIXED);
}

/// A desk whose app loses `after` of its permissions while a call is at work.
fn narrowed(w: &World, after: Allow) -> Desk {
    let app = w.let_in(ALL);
    let data = w.data();
    w.desk_with(DeskHooks {
        after_work: Some(Arc::new(move || {
            // Refused once it has changed: that is fine.
            let _ = Grants::at(&data).set_allow(app.id, ALL, after);
        })),
        ..DeskHooks::default()
    })
}

#[test]
fn permission_taken_away_halfway_gives_the_not_allowed_text() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    w.save_mark("Secret rock");

    let answer = text(narrowed(&w, NONE).call(routes_call()));
    assert!(
        answer.starts_with("This app may not read saved routes"),
        "{answer}"
    );

    let answer = text(narrowed(&w, NONE).call(Call::CheckRoute(CheckRouteArgs {
        route: RouteRef::Saved("Secret cove".into()),
        min_depth_m: None,
        clearance_m: None,
    })));
    assert!(
        answer.starts_with("This app may not read saved routes"),
        "{answer}"
    );

    // Stations may still be named; the marks may not.
    let answer = text(narrowed(&w, NONE).call(find("Secret")));
    assert!(answer.contains(NAV), "{answer}");
    assert!(!answer.contains("Secret rock"), "{answer}");

    let routes_only = Allow {
        routes: true,
        position: false,
    };
    let answer = text(narrowed(&w, routes_only).call(Call::Tracks(TracksArgs::default())));
    assert!(
        answer.starts_with("This app may not read saved tracks"),
        "{answer}"
    );
}

#[test]
fn permission_change_counts_on_the_next_call() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    let app = w.let_in(NONE);
    let desk = w.desk();
    let no = text(desk.call(routes_call()));
    assert!(no.starts_with("This app may not read saved routes"), "{no}");
    let grants = Grants::at(&w.data());
    grants.set_allow(app.id, NONE, ALL).unwrap();
    assert!(text(desk.call(routes_call())).contains("Secret cove"));
    grants.set_allow(app.id, ALL, NONE).unwrap();
    assert!(!text(desk.call(routes_call())).contains("Secret cove"));
    grants.remove(app.id).unwrap();
    assert_eq!(text(desk.call(routes_call())), FIXED);
}

#[test]
fn own_list_is_ignored_once_dhruva_exists() {
    let w = World::bare();
    Grants::at(&w.own()).add(NAME, &w.hash(), ALL).unwrap();
    let desk = w.desk();
    assert!(text(desk.call(routes_call())).contains("Nothing is saved"));
    drop(w.store());
    assert_eq!(text(desk.call(routes_call())), FIXED);
}

#[test]
fn a_dhruva_folder_that_cannot_be_looked_into_shuts_the_gate() {
    let w = World::bare();
    Grants::at(&w.own()).add(NAME, &w.hash(), ALL).unwrap();
    // A file where the folder should be: looking for the data file fails.
    fs::remove_dir(w.data()).unwrap();
    fs::write(w.data(), b"x").unwrap();
    assert_eq!(text(w.desk().call(routes_call())), FIXED);
}

#[test]
fn damaged_list_shuts_everyone_out() {
    let w = World::new();
    w.let_in(ALL);
    let desk = w.desk();
    assert!(text(desk.call(routes_call())).contains(NAV));
    fs::write(w.data().join("connected_apps.json"), b"{not a list").unwrap();
    for call in every_call() {
        assert_eq!(text(desk.call(call)), FIXED);
    }
}

/// Holds work until it is opened, and counts who came.
#[derive(Default)]
struct Latch {
    state: Mutex<(usize, bool)>,
    changed: Condvar,
}

impl Latch {
    fn hold(&self) {
        let mut s = self.state.lock().unwrap();
        s.0 += 1;
        while !s.1 {
            s = self.changed.wait(s).unwrap();
        }
    }

    fn came(&self) -> usize {
        self.state.lock().unwrap().0
    }

    fn open(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

#[test]
fn third_call_waits_and_a_slow_one_answers_in_time() {
    let w = World::new();
    w.let_in(ALL);
    let latch = Arc::new(Latch::default());
    let held = latch.clone();
    let wait = Duration::from_secs(2);
    let desk = Arc::new(w.desk_with(DeskHooks {
        wait: Some(wait),
        before_work: Some(Arc::new(move || held.hold())),
        ..DeskHooks::default()
    }));
    let start = Instant::now();
    let calls: Vec<_> = (0..3)
        .map(|_| {
            let desk = desk.clone();
            thread::spawn(move || text(desk.call(routes_call())))
        })
        .collect();
    for c in calls {
        assert_eq!(c.join().unwrap(), SLOW);
    }
    let took = start.elapsed();
    assert!(
        took >= wait && took < wait + Duration::from_secs(2),
        "{took:?}"
    );
    assert_eq!(latch.came(), 2);

    // Nobody waits any more, but the work goes on: the slots stay taken.
    assert_eq!(text(desk.call(routes_call())), SLOW);
    assert_eq!(latch.came(), 2);

    // A call that waits gets the slot when it comes free.
    let next = {
        let desk = desk.clone();
        thread::spawn(move || text(desk.call(routes_call())))
    };
    thread::sleep(Duration::from_millis(200));
    latch.open();
    assert!(next.join().unwrap().contains(NAV));
    assert_eq!(latch.came(), 3);
}

#[test]
fn a_panicking_tool_gives_an_error_and_the_next_call_works() {
    let w = World::new();
    w.let_in(ALL);
    let panics = Arc::new(AtomicUsize::new(3));
    let left = panics.clone();
    let desk = w.desk_with(DeskHooks {
        wait: Some(Duration::from_secs(5)),
        before_work: Some(Arc::new(move || {
            if left.load(Ordering::SeqCst) > 0 {
                left.fetch_sub(1, Ordering::SeqCst);
                panic!("a test panic with /home/someone in it");
            }
        })),
        ..DeskHooks::default()
    });
    // More panics than there are slots: none is lost.
    for _ in 0..3 {
        assert_eq!(
            text(desk.call(routes_call())),
            "Something went wrong in Dhruva's MCP server. Try again."
        );
    }
    assert!(text(desk.call(routes_call())).contains(NAV));
}

#[test]
fn charts_still_preparing_is_said_and_saved_routes_do_not_wait() {
    static SLOW_ONCE: AtomicBool = AtomicBool::new(true);
    fn slow() {
        if SLOW_ONCE.swap(false, Ordering::SeqCst) {
            thread::sleep(Duration::from_secs(4));
        }
    }
    let w = World::new();
    w.let_in(ALL);
    let desk = w.desk_with(DeskHooks {
        wait: Some(Duration::from_secs(2)),
        reader: ReaderHooks {
            before_check: Some(slow),
            ..ReaderHooks::default()
        },
        ..DeskHooks::default()
    });
    assert_eq!(
        text(desk.call(chart_at_call(40.0))),
        "Still preparing the charts. Ask again in a minute."
    );
    assert!(text(desk.call(routes_call())).contains(NAV));
}

#[test]
fn errors_are_plain_and_name_no_folder() {
    let w = World::new();
    w.let_in(ALL);
    // The reader's folder can't be made: the engine folder is a file.
    let desk = w.desk();
    fs::write(w.own().join("engine"), b"x").unwrap();
    let answer = text(desk.call(chart_at_call(40.0)));
    let tmp = w.tmp.path().to_string_lossy().into_owned();
    assert!(!answer.contains(&tmp), "{answer}");
    assert_eq!(answer, "The charts could not be prepared.");

    let bad = text(desk.call(Call::Routes(RoutesArgs {
        name: None,
        id: Some("nonsense".into()),
    })));
    assert_eq!(bad, "id is not an id from a list.");

    fs::write(w.data().join("dhruva.sqlite"), b"not a database at all").unwrap();
    let broken = text(desk.call(routes_call()));
    assert_eq!(broken, "Dhruva's MCP server could not do that. Try again.");
}

#[test]
fn an_answer_too_long_is_not_cut() {
    let w = World::new();
    w.let_in(ALL);
    let route = w.save_route("Long", 500, &"n".repeat(300));
    let answer = text(w.desk().call(Call::Routes(RoutesArgs {
        name: None,
        id: Some(route.id.to_string()),
    })));
    assert_eq!(
        answer,
        "The answer is too long to send. Ask for less: a smaller area, \
         or one route, station or track."
    );
}

#[test]
fn log_keeps_fifty_and_no_positions() {
    let w = World::new();
    let app = w.let_in(NONE);
    w.save_mark("Secret rock");
    let desk = w.desk();
    for _ in 0..55 {
        desk.call(marks_call());
    }
    desk.call(find("Secret rock"));
    desk.call(Call::RouteTimes(RouteTimesArgs {
        route: RouteRef::Saved("Secret cove".into()),
        speed_kn: 5.0,
        start_utc: None,
    }));

    let log = look_ups(&w.own(), app.id);
    assert_eq!(log.len(), 50);
    assert_eq!(
        (log[0].tool.as_str(), log[0].allowed),
        ("route_times", false)
    );
    assert_eq!((log[1].tool.as_str(), log[1].allowed), ("find_place", true));
    assert_eq!((log[2].tool.as_str(), log[2].allowed), ("marks", false));
    let file = w.own().join("look-ups").join(format!("{}.json", app.id));
    let raw = fs::read_to_string(file).unwrap();
    for kept_out in ["Secret", "40.1", "73.9"] {
        assert!(!raw.contains(kept_out), "{kept_out} in {raw}");
    }
}

#[test]
fn a_log_that_cannot_be_written_does_not_stop_a_call() {
    let w = World::new();
    w.let_in(ALL);
    let desk = w.desk();
    fs::write(w.own().join("look-ups"), b"x").unwrap();
    assert!(text(desk.call(routes_call())).contains(NAV));
}

#[test]
fn own_folder_in_dhruvas_is_refused() {
    let w = World::new();
    let refused = |own: &Path| {
        let mut cfg = w.config();
        cfg.reader.own_dir = own.to_path_buf();
        Desk::new(cfg).is_err()
    };
    assert!(refused(&w.data()));
    assert!(refused(&w.data().join("mcp")));
    assert!(refused(&w.tmp.path().join("none/../dhruva/mcp")));
    let link = w.tmp.path().join("link");
    symlink(w.data(), &link).unwrap();
    assert!(refused(&link.join("mcp")));
    assert!(!w.data().join("mcp").exists());
    assert!(!w.data().join("keys").exists());
}

#[test]
fn desk_can_be_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    shared::<Desk>();
}

#[test]
fn a_saved_route_without_the_permission_opens_no_reader() {
    let w = World::new();
    w.let_in(NONE);
    let answer = text(w.desk().call(Call::CheckRoute(CheckRouteArgs {
        route: RouteRef::Saved("Secret cove".into()),
        min_depth_m: None,
        clearance_m: None,
    })));
    assert!(
        answer.starts_with("This app may not read saved routes"),
        "{answer}"
    );
    assert!(!w.reader_opened());
}
