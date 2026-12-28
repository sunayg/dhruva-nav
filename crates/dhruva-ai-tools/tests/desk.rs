// SPDX-License-Identifier: GPL-3.0-or-later

//! The tool desk: every call goes through the gate.

#[path = "../../dhruva-s57/tests/support/s57_writer.rs"]
mod s57_writer;

use std::fs;
use std::net::IpAddr;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use dhruva_ai_tools::desk::{Call, Caller, Desk, DeskConfig, DeskHooks, Entry, Reply};
use dhruva_ai_tools::gate::{Allow, AppGrant, AppKey, Grants, code};
use dhruva_ai_tools::look_ups::look_ups;
use dhruva_ai_tools::pairing::{PairingEvent, Window};
use dhruva_ai_tools::reader::{ReaderConfig, ReaderHooks};
use dhruva_ai_tools::tools::*;
use dhruva_ai_tools::vpn::{Switch, VpnKey, save_switch};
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
            name: Some(NAME.into()),
            dhruva_data: self.data(),
            reader: ReaderConfig {
                own_dir: self.own(),
                dhruva_data: Some(self.data()),
                charts: vec![self.charts()],
                tides: Vec::new(),
                plugin_host: None,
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

fn text(r: Reply) -> String {
    match r.answer {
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
            route: route.clone(),
            speed_kn: 5.0,
            start_utc: None,
        }),
        Call::BoatStatus,
        Call::AlarmStatus,
        Call::Weather(WeatherArgs {
            point: Some(point),
            ..WeatherArgs::default()
        }),
        Call::ProposeRoute(ProposeRouteArgs {
            name: "x".into(),
            points: vec![
                RoutePoint {
                    lat_deg: 40.0,
                    lon_deg: -73.95,
                    name: None,
                };
                2
            ],
            note: None,
        }),
        Call::ProposeMarks(ProposeMarksArgs {
            points: vec![MarkPoint {
                lat_deg: 40.0,
                lon_deg: -73.95,
                name: "x".into(),
            }],
            note: None,
        }),
        Call::ProposeFollow(ProposeFollowArgs {
            route: "x".into(),
            note: None,
        }),
        Call::MyDrafts,
    ]
}

/// What a tool that needs a permission says without it, and only that.
#[test]
fn each_tool_without_its_permission_says_only_that() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    w.let_in(NONE);
    let desk = w.desk();
    let live = "This app may not read the boat's position or alarms. A person can allow \
                position in Dhruva, under Settings › Connected apps.";
    let routes = "This app may not read saved routes and marks. A person can allow it in \
                  Dhruva, under Settings › Connected apps.";
    for (call, want) in [
        (Call::BoatStatus, live),
        (Call::AlarmStatus, live),
        (
            Call::ProposeFollow(ProposeFollowArgs {
                route: "Secret cove".into(),
                note: None,
            }),
            routes,
        ),
        (
            Call::Weather(WeatherArgs {
                route: Some(RouteRef::Saved("Secret cove".into())),
                speed_kn: Some(5.0),
                ..WeatherArgs::default()
            }),
            routes,
        ),
    ] {
        let reply = desk.call(call);
        assert!(reply.is_error);
        assert_eq!(text(reply), want);
    }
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

/// A call that takes too long, while the app is removed.
#[test]
fn removed_during_a_timed_out_call_gets_nothing() {
    let w = World::new();
    let app = w.let_in(ALL);
    let data = w.data();
    let desk = w.desk_with(DeskHooks {
        wait: Some(Duration::from_millis(500)),
        before_work: Some(Arc::new(move || {
            let _ = Grants::at(&data).remove(app.id);
            thread::sleep(Duration::from_secs(2));
        })),
        ..DeskHooks::default()
    });
    assert_eq!(text(desk.call(routes_call())), FIXED);
}

#[test]
fn removed_while_waiting_for_a_slot_gets_nothing() {
    let w = World::new();
    let app = w.let_in(ALL);
    let latch = Arc::new(Latch::default());
    let held = latch.clone();
    let desk = Arc::new(w.desk_with(DeskHooks {
        wait: Some(Duration::from_secs(2)),
        before_work: Some(Arc::new(move || held.hold())),
        ..DeskHooks::default()
    }));
    let call = |desk: &Arc<Desk>| {
        let desk = desk.clone();
        thread::spawn(move || text(desk.call(routes_call())))
    };
    let first: Vec<_> = (0..2).map(|_| call(&desk)).collect();
    let start = Instant::now();
    while latch.came() < 2 {
        assert!(start.elapsed() < EVENT_WAIT);
        thread::sleep(Duration::from_millis(10));
    }
    let third = call(&desk);
    thread::sleep(Duration::from_millis(300));
    Grants::at(&w.data()).remove(app.id).unwrap();
    assert_eq!(third.join().unwrap(), FIXED);
    assert_eq!(latch.came(), 2);
    for c in first {
        assert_eq!(c.join().unwrap(), FIXED);
    }
    latch.open();
}

#[test]
fn removed_before_a_panic_gets_nothing() {
    let w = World::new();
    let app = w.let_in(ALL);
    let data = w.data();
    let desk = w.desk_with(DeskHooks {
        before_work: Some(Arc::new(move || {
            let _ = Grants::at(&data).remove(app.id);
            panic!("a test panic");
        })),
        ..DeskHooks::default()
    });
    assert_eq!(text(desk.call(routes_call())), FIXED);
}

/// Every text a tool writes about a bad question gets to the caller as it is.
#[test]
fn what_a_tool_says_about_a_bad_question_is_passed_on() {
    let w = World::new();
    w.let_in(ALL);
    let desk = w.desk();
    let p = |lat_deg, lon_deg| Point { lat_deg, lon_deg };
    let ok = p(40.0, -73.95);
    let check = |route, min_depth_m, clearance_m| {
        Call::CheckRoute(CheckRouteArgs {
            route,
            min_depth_m,
            clearance_m,
        })
    };
    let times = |speed_kn, start: Option<&str>| {
        Call::RouteTimes(RouteTimesArgs {
            route: RouteRef::Points(vec![ok, ok]),
            speed_kn,
            start_utc: start.map(Into::into),
        })
    };
    let tides = |station_id: Option<&str>, point, date: Option<&str>| {
        Call::Tides(TidesArgs {
            station_id: station_id.map(Into::into),
            point,
            date: date.map(Into::into),
        })
    };
    let image = |centre, width_nm| {
        Call::ChartImage(ChartImageArgs {
            centre,
            width_nm,
            mode: None,
        })
    };
    let marks = |south_deg, north_deg, name: Option<&str>| {
        Call::Marks(MarksArgs {
            name: name.map(Into::into),
            south_deg,
            west_deg: south_deg,
            north_deg,
            east_deg: north_deg,
        })
    };
    let routes = |name: Option<&str>, id: Option<&str>| {
        Call::Routes(RoutesArgs {
            name: name.map(Into::into),
            id: id.map(Into::into),
        })
    };
    let nil = uuid::Uuid::nil().to_string();
    let bad = [
        (chart_at_call(91.5), "point: latitude 91.5 is not"),
        (chart_at_call(f64::NAN), "point: latitude NaN is not"),
        (
            check(RouteRef::Points(vec![ok, p(1.0, -1e30)]), None, None),
            "Point 2: longitude",
        ),
        (
            check(RouteRef::Points(vec![ok]), None, None),
            "A route needs 2 to 500 points. This one has 1.",
        ),
        (
            check(RouteRef::Points(vec![ok, ok]), Some(-1.0), None),
            "min_depth_m must be 0 to 1000.",
        ),
        (
            check(RouteRef::Points(vec![ok, ok]), None, Some(-1.0)),
            "clearance_m must be 0 to 5000.",
        ),
        (
            check(RouteRef::Saved("none".into()), None, None),
            "No saved route",
        ),
        (times(0.0, None), "speed_kn must be"),
        (times(5.0, Some("soon")), "start_utc must be a UTC time"),
        (tides(None, None, None), "Give a point or a station_id"),
        (tides(None, Some(ok), Some("x")), "date needs a station_id."),
        (tides(Some("none"), None, Some("x")), "date must be like"),
        (tides(Some("none"), None, None), "No station has that"),
        (image(p(86.0, 0.0), 1.0), "centre: there is no picture"),
        (image(ok, 0.1), "width_nm must be"),
        (find(""), "name must have"),
        (marks(Some(1.0), None, None), "A box needs"),
        (marks(Some(2.0), Some(1.0), None), "south_deg is above"),
        (
            marks(Some(1.0), Some(2.0), Some("a")),
            "Give a name or a box",
        ),
        (marks(Some(95.0), Some(2.0), None), "south west corner:"),
        (marks(Some(1.0), Some(200.0), None), "north east corner:"),
        (routes(Some("a"), Some(&nil)), "Give a name or an id"),
        (routes(None, Some(&nil)), "No saved route has that id."),
        (
            Call::Tracks(TracksArgs {
                id: Some(nil.clone()),
                ..TracksArgs::default()
            }),
            "No saved track has that id.",
        ),
    ];
    for (call, want) in bad {
        let got = text(desk.call(call));
        assert!(got.starts_with(want), "{want}: {got}");
    }
}

#[test]
fn a_dhruva_folder_with_dots_is_refused() {
    let w = World::new();
    let mut cfg = w.config();
    cfg.dhruva_data = w.tmp.path().join("none/../dhruva");
    assert!(Desk::new(cfg).is_err());
    assert!(!w.own().exists());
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

    desk.call(chart_at_call(12.345678));
    let log = look_ups(&w.own(), app.id);
    assert_eq!(log.len(), 50);
    assert_eq!(log[0].tool, "chart_at");
    let log = &log[1..];
    assert_eq!(
        (log[0].tool.as_str(), log[0].allowed),
        ("route_times", false)
    );
    assert_eq!((log[1].tool.as_str(), log[1].allowed), ("find_place", true));
    assert_eq!((log[2].tool.as_str(), log[2].allowed), ("marks", false));
    // Each entry holds these three things and nothing else.
    let file = w.own().join("look-ups").join(format!("{}.json", app.id));
    let entries: Vec<serde_json::Map<String, serde_json::Value>> =
        serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    for entry in entries {
        let mut keys: Vec<&String> = entry.keys().collect();
        keys.sort();
        assert_eq!(keys, ["allowed", "at", "tool"]);
        let tool = entry["tool"].as_str().unwrap();
        assert!(
            ["marks", "find_place", "route_times", "chart_at"].contains(&tool),
            "{tool}"
        );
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

#[test]
fn a_refusal_or_an_error_is_marked_as_one() {
    let w = World::new();
    let desk = w.desk();
    assert!(desk.call(routes_call()).is_error);
    w.let_in(NONE);
    assert!(desk.call(routes_call()).is_error);
    assert!(desk.call(chart_at_call(91.0)).is_error);
    let call = Call::RouteTimes(RouteTimesArgs {
        route: RouteRef::Points(vec![
            Point {
                lat_deg: 40.0,
                lon_deg: -73.95,
            };
            2
        ]),
        speed_kn: 5.0,
        start_utc: None,
    });
    assert!(!desk.call(call).is_error);
}

#[test]
fn raw_arguments_are_read_only_for_an_app_that_is_let_in() {
    let w = World::new();
    let desk = w.desk();
    let raw = |tool: &str, args: serde_json::Value| {
        let args = args.as_object().unwrap().clone();
        let reply = desk.call_raw(tool, args);
        let Answer::Text(text) = reply.answer else {
            panic!("{:?}", reply.answer);
        };
        (text, reply.is_error)
    };
    let bad = serde_json::json!({"point": {"lat_deg": 1.0}});
    assert_eq!(raw("chart_at", bad.clone()), (FIXED.to_string(), true));
    w.let_in(NONE);
    assert_eq!(
        raw("chart_at", bad),
        (
            "These arguments don't fit chart_at. In point: missing field `lon_deg`.".to_string(),
            true
        )
    );
    // What is echoed is short and printable.
    let long = format!("a\n{}", "b".repeat(5000));
    let (text, _) = raw("tides", serde_json::json!({ long: 1 }));
    assert!(text.len() < 400 && !text.contains('\n'), "{text}");
    let (text, is_error) = raw(
        "route_times",
        serde_json::json!({"speed_kn": 5.0, "route": {"points": [
            {"lat_deg": 40.0, "lon_deg": -73.95},
            {"lat_deg": 40.1, "lon_deg": -73.95},
        ]}}),
    );
    assert!(!is_error, "{text}");
}

#[test]
fn raw_arguments_from_another_device_use_its_own_permission() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    w.let_in(ALL);
    let (hash, _) = let_in_vpn(&w, NONE);
    let desk = w.desk();
    let caller = over_vpn(&hash);
    let routes = |reply: Reply| text(reply).contains("Secret cove");
    assert!(routes(desk.call_raw("routes", Default::default())));
    let refused = desk.call_raw_for(&caller, "routes", Default::default());
    assert!(refused.is_error && !routes(refused));
    // And the other way round.
    let (hash, _) = let_in_vpn(&w, ALL);
    let answer = desk.call_raw_for(&over_vpn(&hash), "routes", Default::default());
    assert!(!answer.is_error && routes(answer));
}

fn phone() -> IpAddr {
    "100.101.102.103".parse().unwrap()
}

fn over_vpn(key_sha256: &str) -> Caller {
    Caller::Vpn {
        key_sha256: key_sha256.into(),
        device: phone(),
    }
}

fn switch(w: &World, on: bool) {
    save_switch(&w.data(), &Switch { on, device: None }).unwrap();
}

/// A desk as the server for other devices has it: no app of its own.
fn vpn_desk(w: &World, hooks: DeskHooks) -> Desk {
    let cfg = DeskConfig {
        name: None,
        ..w.config()
    };
    Desk::with_hooks(cfg, hooks).unwrap()
}

/// An app on another device that was let in, with the switch on.
fn let_in_vpn(w: &World, allow: Allow) -> (String, AppGrant) {
    switch(w, true);
    let hash = VpnKey::make().unwrap().sha256();
    let app = Grants::at(&w.data())
        .add_vpn("Phone", &hash, allow)
        .unwrap();
    (hash, app)
}

#[test]
fn vpn_app_gets_the_code_then_an_answer_after_the_yes() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    switch(&w, true);
    let desk = vpn_desk(&w, DeskHooks::default());
    let key = VpnKey::make().unwrap();
    let (hash, caller) = (key.sha256(), over_vpn(&key.sha256()));
    let (send, events) = channel();
    let window = Window::open(&w.data(), send).unwrap();
    window.expect("Phone", &key).unwrap();

    let want = code_text(&code(&hash));
    assert_eq!(text(desk.call_for(&caller, routes_call())), want);
    assert_eq!(desk.entry(&hash, phone()), Entry::Waiting);
    let (id, shown) = request(&events);
    assert_eq!(shown, code(&hash));
    window.answer(id, Some(ALL)).unwrap();
    drop(window);

    assert_eq!(desk.entry(&hash, phone()), Entry::In);
    let answer = text(desk.call_for(&caller, routes_call()));
    assert!(answer.contains("Secret cove"), "{answer}");
    // It has no app on this computer to speak for.
    assert_eq!(text(desk.call(routes_call())), FIXED);
}

#[test]
fn switch_off_halfway_through_a_call_gives_nothing() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    let (hash, _) = let_in_vpn(&w, ALL);
    let data = w.data();
    let desk = vpn_desk(
        &w,
        DeskHooks {
            after_work: Some(Arc::new(move || {
                let off = Switch::default();
                save_switch(&data, &off).unwrap();
            })),
            ..DeskHooks::default()
        },
    );
    let caller = over_vpn(&hash);
    assert_eq!(text(desk.call_for(&caller, routes_call())), FIXED);
    // And from the start.
    assert_eq!(text(desk.call_for(&caller, routes_call())), FIXED);
    assert_eq!(desk.entry(&hash, phone()), Entry::Out);
}

#[test]
fn switched_off_a_new_key_shows_nothing() {
    let w = World::new();
    let desk = vpn_desk(&w, DeskHooks::default());
    let key = VpnKey::make().unwrap();
    let (send, events) = channel();
    let window = Window::open(&w.data(), send).unwrap();
    window.expect("Phone", &key).unwrap();
    let caller = over_vpn(&key.sha256());
    assert_eq!(text(desk.call_for(&caller, routes_call())), FIXED);
    assert_eq!(desk.entry(&key.sha256(), phone()), Entry::Out);
    assert!(events.try_recv().is_err());
}

#[test]
fn removed_halfway_through_a_call_gives_nothing_over_a_vpn() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    let (hash, app) = let_in_vpn(&w, ALL);
    let data = w.data();
    let desk = vpn_desk(
        &w,
        DeskHooks {
            after_work: Some(Arc::new(move || {
                let _ = Grants::at(&data).remove(app.id);
            })),
            ..DeskHooks::default()
        },
    );
    assert_eq!(text(desk.call_for(&over_vpn(&hash), routes_call())), FIXED);
}

#[test]
fn a_vpn_key_on_this_computer_gives_nothing() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    switch(&w, true);
    let grants = Grants::at(&w.data());
    // The hash of this computer's app, listed as on another device.
    grants.add_vpn(NAME, &w.hash(), ALL).unwrap();
    let desk = w.desk();
    assert_eq!(text(desk.call(routes_call())), FIXED);
    // And an app of this computer, called from another device.
    grants.remove(grants.list().unwrap()[0].id).unwrap();
    grants.add(NAME, &w.hash(), ALL).unwrap();
    let caller = over_vpn(&w.hash());
    assert_eq!(text(desk.call_for(&caller, routes_call())), FIXED);
    assert_eq!(desk.entry(&w.hash(), phone()), Entry::Out);
}

#[test]
fn without_dhruva_the_servers_own_list_counts_and_there_is_no_switch() {
    let w = World::bare();
    let hash = VpnKey::make().unwrap().sha256();
    let desk = vpn_desk(&w, DeskHooks::default());
    assert_eq!(desk.entry(&hash, phone()), Entry::Out);
    Grants::at(&w.own()).add_vpn("Phone", &hash, ALL).unwrap();
    assert_eq!(desk.entry(&hash, phone()), Entry::In);
    let answer = text(desk.call_for(&over_vpn(&hash), chart_at_call(40.0)));
    assert_ne!(answer, FIXED);
}

#[test]
fn one_vpn_app_can_not_take_both_slots() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    w.let_in(ALL);
    let (hash, app) = let_in_vpn(&w, ALL);
    let latch = Arc::new(Latch::default());
    let held = latch.clone();
    let desk = Arc::new(w.desk_with(DeskHooks {
        before_work: Some(Arc::new(move || held.hold())),
        ..DeskHooks::default()
    }));
    let (send, answers) = channel();
    let spawn = |caller: Caller| {
        let (desk, send) = (desk.clone(), send.clone());
        thread::spawn(move || send.send(text(desk.call_for(&caller, routes_call()))))
    };
    let at_work = |n| {
        let start = Instant::now();
        while latch.came() < n {
            assert!(start.elapsed() < EVENT_WAIT, "not at work");
            thread::yield_now();
        }
    };
    spawn(over_vpn(&hash));
    at_work(1);
    // One of these two waits, and the other is sent away at once.
    spawn(over_vpn(&hash));
    spawn(over_vpn(&hash));
    assert_eq!(answers.recv_timeout(EVENT_WAIT).unwrap(), SLOW);
    assert_eq!(latch.came(), 1, "the waiting one took no slot");
    // The other slot is free for another app.
    spawn(Caller::Computer);
    at_work(2);
    latch.open();
    for _ in 0..3 {
        let answer = answers.recv_timeout(EVENT_WAIT).unwrap();
        assert!(answer.contains("Secret cove"), "{answer}");
    }
    assert_eq!(latch.came(), 3);
    // The call sent away wrote nothing.
    assert_eq!(look_ups(&w.own(), app.id).len(), 2);
}

#[test]
fn two_vpn_apps_at_once_have_their_own_codes_and_permissions() {
    let w = World::new();
    w.save_route("Secret cove", 3, "p");
    switch(&w, true);
    let latch = Arc::new(Latch::default());
    let held = latch.clone();
    let desk = Arc::new(vpn_desk(
        &w,
        DeskHooks {
            before_work: Some(Arc::new(move || held.hold())),
            ..DeskHooks::default()
        },
    ));
    let (send, events) = channel();
    let window = Window::open(&w.data(), send).unwrap();
    let mut hashes = Vec::new();
    for allow in [ALL, NONE] {
        let key = VpnKey::make().unwrap();
        let hash = key.sha256();
        window.expect("Phone", &key).unwrap();
        let want = code_text(&code(&hash));
        assert_eq!(text(desk.call_for(&over_vpn(&hash), routes_call())), want);
        let (id, shown) = request(&events);
        assert_eq!(shown, code(&hash));
        window.answer(id, Some(allow)).unwrap();
        hashes.push(hash);
    }
    let answers: Vec<_> = hashes
        .iter()
        .map(|hash| {
            let (desk, caller) = (desk.clone(), over_vpn(hash));
            thread::spawn(move || text(desk.call_for(&caller, routes_call())))
        })
        .collect();
    let start = Instant::now();
    while latch.came() < 2 {
        assert!(start.elapsed() < EVENT_WAIT, "not both at work");
        thread::yield_now();
    }
    latch.open();
    let answers: Vec<String> = answers.into_iter().map(|a| a.join().unwrap()).collect();
    assert!(answers[0].contains("Secret cove"), "{}", answers[0]);
    assert!(!answers[1].contains("Secret cove"), "{}", answers[1]);
}

#[test]
fn a_caller_says_neither_hash_nor_address_when_printed() {
    let hash = VpnKey::make().unwrap().sha256();
    let printed = format!("{:?}", over_vpn(&hash));
    assert!(!printed.contains(&hash), "{printed}");
    assert!(!printed.contains("100.101"), "{printed}");
}

#[test]
fn an_app_not_let_in_opens_no_reader() {
    let w = World::new();
    switch(&w, true);
    let ran = Arc::new(AtomicUsize::new(0));
    let count = ran.clone();
    let desk = vpn_desk(
        &w,
        DeskHooks {
            before_work: Some(Arc::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
            })),
            ..DeskHooks::default()
        },
    );
    let hash = VpnKey::make().unwrap().sha256();
    for call in every_call() {
        assert_eq!(text(desk.call_for(&over_vpn(&hash), call)), FIXED);
    }
    assert_eq!(desk.entry(&hash, phone()), Entry::Out);
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    assert!(!w.reader_opened());
    assert!(!w.own().join("look-ups").exists());
}

#[test]
fn unknown_keys_are_asked_about_one_at_a_time() {
    let w = World::new();
    let (known, _) = let_in_vpn(&w, ALL);
    // A Dhruva that takes calls and never answers: each question waits 2 s.
    let silent = UnixListener::bind(w.data().join("ai.sock")).unwrap();
    let desk = Arc::new(vpn_desk(&w, DeskHooks::default()));
    let start = Instant::now();
    let asking: Vec<_> = (0..4)
        .map(|_| {
            let desk = desk.clone();
            let hash = VpnKey::make().unwrap().sha256();
            thread::spawn(move || desk.entry(&hash, phone()))
        })
        .collect();
    // A known key does not wait behind them.
    thread::sleep(Duration::from_millis(200));
    let before = Instant::now();
    assert_eq!(desk.entry(&known, phone()), Entry::In);
    assert!(before.elapsed() < Duration::from_secs(1), "{before:?}");
    for thread in asking {
        // Dhruva says nothing: the key may be the one it waits for.
        assert_eq!(thread.join().unwrap(), Entry::Busy);
    }
    // Nobody waits its turn without end: not 4 times 2 s.
    assert!(start.elapsed() < Duration::from_secs(6), "{start:?}");
    silent.set_nonblocking(true).unwrap();
    let calls = std::iter::from_fn(|| silent.accept().ok()).count();
    assert!((1..=2).contains(&calls), "{calls} at Dhruva at once");
}

/// A key Dhruva knows of is not "out" while it can't answer for it: the guard
/// counts only keys nobody knows as wrong ones.
#[test]
fn busy_and_refused_are_told_from_unknown() {
    let w = World::new();
    switch(&w, true);
    let desk = vpn_desk(&w, DeskHooks::default());
    let key = VpnKey::make().unwrap();
    let hash = key.sha256();
    let (send, events) = channel();
    let window = Window::open(&w.data(), send).unwrap();
    window.expect("Phone", &key).unwrap();
    // Another app's request is on the page.
    w.desk().call(routes_call());
    let (id, _) = request(&events);
    assert_eq!(desk.entry(&hash, phone()), Entry::Busy);
    let stranger = VpnKey::make().unwrap().sha256();
    assert_eq!(desk.entry(&stranger, phone()), Entry::Out);
    window.answer(id, None).unwrap();

    // The person refuses this one: known, and still not a guess.
    assert_eq!(desk.entry(&hash, phone()), Entry::Waiting);
    let (id, _) = request(&events);
    window.answer(id, None).unwrap();
    assert_eq!(desk.entry(&hash, phone()), Entry::Busy);
}
