// SPDX-License-Identifier: GPL-3.0-or-later

//! The tools that need an open Dhruva, through the desk: a fake Dhruva on a
//! real socket, and real draft files.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{TimeDelta, Utc};
use dhruva_ai_tools::desk::{Call, Caller, Desk, DeskConfig, DeskHooks, Reply};
use dhruva_ai_tools::drafts_box::{BoxPoint, DraftBox, DraftState, Proposal};
use dhruva_ai_tools::gate::{Allow, AppGrant, AppKey, Grants};
use dhruva_ai_tools::live::{
    AlarmsNow, Ask, BoatNow, DraftNow, FixNow, Live, No, OpenDesk, RouteNow, Told, WeatherAsk,
    WeatherNow, WeatherValue, words,
};
use dhruva_ai_tools::reader::ReaderConfig;
use dhruva_ai_tools::tools::*;
use dhruva_ai_tools::vpn::{Switch, VpnKey, save_switch};
use dhruva_core::LatLon;
use dhruva_engine::store::Store;
use dhruva_engine::{Engine, EngineConfig, Route, Waypoint};
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;

const NAME: &str = "Test app";
const NAV: &str = "Check it on the chart. Not for primary navigation.";
const NOTHING: &str = "Nothing is saved or started until a person approves it in Dhruva.";
const CLOSED: &str = "Can't tell: Dhruva is not open on this computer, or needs an update.";
const ALARMS_CLOSED: &str = "Can't tell: Dhruva is not open on this computer, or needs an update. \
     This does not mean that all is well. Look at Dhruva.";
const NO_ANSWER: &str = "Can't tell: Dhruva did not answer in time. Look at Dhruva.";
const LATE: &str = "Look at my_drafts before you propose again. Nothing is saved or started \
     until a person approves it in Dhruva.";
const WAITS: &str = "The draft waits. A person sees it when Dhruva next opens on this computer.";
const FIXED: &str = "Not connected. In Dhruva, open Settings › Connected apps.";
const ALL: Allow = Allow {
    routes: true,
    position: true,
};

struct World {
    tmp: TempDir,
}

impl World {
    fn new() -> World {
        let w = World::bare();
        let mut cfg = EngineConfig::new(w.data(), Vec::new());
        cfg.no_tick_thread = true;
        cfg.plugins_disabled = true;
        let e = Engine::open(cfg).unwrap();
        assert!(e.wait_for_data_open(Duration::from_secs(10)));
        w
    }

    /// Without Dhruva's data file.
    fn bare() -> World {
        let tmp = TempDir::new().unwrap();
        fs::create_dir_all(tmp.path().join("dhruva")).unwrap();
        World { tmp }
    }

    fn data(&self) -> PathBuf {
        self.tmp.path().join("dhruva")
    }

    fn own(&self) -> PathBuf {
        self.tmp.path().join("own")
    }

    fn config(&self) -> DeskConfig {
        DeskConfig {
            name: Some(NAME.into()),
            dhruva_data: self.data(),
            reader: ReaderConfig {
                own_dir: self.own(),
                dhruva_data: Some(self.data()),
                charts: Vec::new(),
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

    fn let_in(&self, allow: Allow) -> AppGrant {
        let key = AppKey::load_or_make(&self.own(), NAME).unwrap();
        Grants::at(&self.data())
            .add(NAME, &key.sha256(), allow)
            .unwrap()
    }

    fn save_route(&self, name: &str, points: usize) -> Route {
        let route = Route {
            id: Uuid::new_v4(),
            name: name.into(),
            points: (0..points)
                .map(|i| Waypoint {
                    id: Uuid::new_v4(),
                    name: "Secret point".into(),
                    pos: LatLon {
                        lat: 40.0 + i as f64 * 0.1,
                        lon: -73.95,
                    },
                    sym: None,
                    note: None,
                    created: None,
                    eta: None,
                })
                .collect(),
        };
        Store::open(&self.data().join("dhruva.sqlite"))
            .unwrap()
            .save_route(&route)
            .unwrap();
        route
    }

    fn drafts(&self, app: &AppGrant) -> DraftBox {
        DraftBox::at(&self.own(), app.id)
    }

    fn open(&self, fake: Fake) -> (OpenDesk, Arc<Fake>) {
        let fake = Arc::new(fake);
        (OpenDesk::start(&self.data(), fake.clone()).unwrap(), fake)
    }
}

type Act = Box<dyn Fn(&AppGrant, &Ask) -> Result<Told, No> + Send + Sync>;

struct Fake {
    act: Act,
    asked: Mutex<Vec<Ask>>,
}

impl Live for Fake {
    fn answer(&self, app: &AppGrant, ask: Ask, _: Instant) -> Result<Told, No> {
        self.asked.lock().unwrap().push(ask.clone());
        (self.act)(app, &ask)
    }

    fn mind(&self) {}
}

fn fake(act: impl Fn(&AppGrant, &Ask) -> Result<Told, No> + Send + Sync + 'static) -> Fake {
    Fake {
        act: Box::new(act),
        asked: Mutex::default(),
    }
}

fn fix(age_s: i64) -> FixNow {
    FixNow {
        lat_deg: 40.123456,
        lon_deg: -73.9,
        age_s,
        accuracy_m: Some(4.0),
        sog_kn: Some(5.25),
        cog_deg: Some(359.7),
    }
}

fn boat(age_s: i64, simulator: bool) -> Told {
    Told::Boat(BoatNow {
        fix: Some(fix(age_s)),
        simulator,
        route: Some(RouteNow {
            name: Some("Home\nrun".into()),
            next_name: Some("Bar".into()),
            next_point: Some(2),
            points: 3,
            to_next_nm: Some(1.234),
            bearing_deg: Some(90.0),
            off_track_nm: Some(0.1),
            arrive_ms: Some(0),
            finished: false,
        }),
    })
}

fn alarms() -> AlarmsNow {
    AlarmsNow {
        known: true,
        simulator: false,
        anchor: "off".into(),
        anchor_alarm: false,
        anchor_distance_m: None,
        anchor_radius_m: None,
        mob: false,
        mob_sounding: false,
        mob_elapsed_s: None,
        problems: Vec::new(),
    }
}

/// A Dhruva that answers drafts from the real files.
fn reads_drafts(w: &World) -> Fake {
    let own = w.own();
    fake(move |app, ask| {
        let Ask::Draft { id } = ask else {
            return Err(No::Failed);
        };
        let waiting = DraftBox::at(&own, app.id)
            .read(*id, &app.key_sha256, Utc::now())
            .map_err(No::Refused)?;
        let summary = match waiting.proposal {
            Proposal::Route { name, points } => format!("{name}: {} points", points.len()),
            Proposal::Marks { marks } => format!("{} marks", marks.len()),
            Proposal::Follow { .. } => "Follow".to_string(),
            Proposal::PluginRun { .. } => "Download".to_string(),
        };
        Ok(Told::Draft(DraftNow {
            summary,
            warning: Some("Not checked yet.".into()),
        }))
    })
}

fn said(r: Reply) -> (String, bool) {
    let Answer::Text(text) = r.answer else {
        panic!("{:?}", r.answer);
    };
    (text, r.is_error)
}

/// A good answer, which ends with the fixed note.
fn ok(r: Reply) -> Value {
    let (text, is_error) = said(r);
    assert!(!is_error, "{text}");
    assert!(text.ends_with(&format!("\"note\":\"{NAV}\"}}")), "{text}");
    serde_json::from_str(&text).unwrap()
}

fn error(r: Reply) -> String {
    let (text, is_error) = said(r);
    assert!(is_error, "{text}");
    text
}

fn route_call() -> Call {
    Call::ProposeRoute(ProposeRouteArgs {
        name: "To the bar".into(),
        points: [40.0, 40.1]
            .map(|lat_deg| RoutePoint {
                lat_deg,
                lon_deg: -73.95,
                name: None,
            })
            .to_vec(),
        note: None,
    })
}

fn marks_call() -> Call {
    Call::ProposeMarks(ProposeMarksArgs {
        points: vec![MarkPoint {
            lat_deg: 40.0,
            lon_deg: -73.95,
            name: "Rock".into(),
        }],
        note: Some("Seen at low water".into()),
    })
}

fn follow(route: &str) -> Call {
    Call::ProposeFollow(ProposeFollowArgs {
        route: route.into(),
        note: None,
    })
}

fn at_point(hours: u32, step_h: u32) -> Call {
    Call::Weather(WeatherArgs {
        point: Some(Point {
            lat_deg: 40.0,
            lon_deg: -73.95,
        }),
        time_utc: Some("2026-05-01T00:00:00Z".into()),
        hours: Some(hours),
        step_h: Some(step_h),
        ..WeatherArgs::default()
    })
}

fn along(route: &str) -> Call {
    Call::Weather(WeatherArgs {
        route: Some(RouteRef::Saved(route.into())),
        time_utc: Some("2026-05-01T00:00:00Z".into()),
        speed_kn: Some(6.0),
        ..WeatherArgs::default()
    })
}

fn wind(places: &[WeatherAsk]) -> Result<Told, No> {
    Ok(Told::Weather(WeatherNow {
        available: true,
        plugins_on: true,
        values: (0..places.len())
            .map(|ask| WeatherValue {
                ask,
                what: "wind_speed_kn".into(),
                value: 12.346,
                from_deg: Some(270.0),
                towards_deg: None,
                level: "10 m".into(),
                source: "Model\nA".into(),
                run_ms: 0,
            })
            .collect(),
        unreadable: 0,
        last_valid_ms: None,
    }))
}

#[test]
fn boat_status_gives_the_position_and_the_route() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| Ok(boat(5, false))));
    let a = ok(w.desk().call(Call::BoatStatus));
    assert_eq!(
        a["summary"],
        "Position from 5 seconds ago. Following a route: next is point 2 of 3, 1.23 nm away. \
         The boat is 0.1 nm right of the track. At this speed it reaches that point at \
         1970-01-01T00:00:00Z."
    );
    assert_eq!(a["route"]["off_track_nm"], 0.1);
    assert_eq!(a["route"]["off_track_side"], "right");
    assert_eq!(a["route"]["finished"], false);
    assert_eq!(a["position"]["lat_deg"], 40.12346);
    assert_eq!(a["age_s"], 5);
    assert_eq!(a["cog_deg"], 0);
    assert_eq!(a["sog_kn"], 5.3);
    assert_eq!(a["route"]["to_next_nm"], 1.23);
    assert_eq!(a["route"]["next_arrive_utc"], "1970-01-01T00:00:00Z");
    assert!(a["route"].get("arrive_utc").is_none());
    assert!(a["source"].as_str().unwrap().contains("Dhruva"));
}

#[test]
fn an_old_fix_and_the_simulator_are_said_first() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| Ok(boat(14 * 60 + 20, true))));
    let (text, _) = said(w.desk().call(Call::BoatStatus));
    assert!(
        text.starts_with(
            "{\"summary\":\"The simulator is on. This is not the boat's real position. \
             No new position for 14 minutes. The boat may have moved. "
        ),
        "{text}"
    );
}

#[test]
fn route_progress_says_the_side_and_a_finished_route_from_one_with_no_position() {
    let w = World::new();
    w.let_in(ALL);
    let route = Arc::new(Mutex::new((Some(-0.25), Some(2), false)));
    let now = route.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        let (off_track_nm, next_point, finished) = *now.lock().unwrap();
        let Told::Boat(mut told) = boat(1, false) else {
            unreachable!()
        };
        let r = told.route.as_mut().unwrap();
        r.off_track_nm = off_track_nm;
        r.next_point = next_point;
        r.finished = finished;
        if next_point.is_none() {
            (r.to_next_nm, r.arrive_ms) = (None, None);
        }
        Ok(Told::Boat(told))
    }));
    let desk = w.desk();
    let a = ok(desk.call(Call::BoatStatus));
    assert_eq!(a["route"]["off_track_nm"], 0.25);
    assert_eq!(a["route"]["off_track_side"], "left");
    let said = a["summary"].as_str().unwrap();
    assert!(said.contains("0.25 nm left of the track."), "{said}");

    // On the track, or not known: no side.
    for off in [Some(0.0), None] {
        *route.lock().unwrap() = (off, Some(2), false);
        let a = ok(desk.call(Call::BoatStatus));
        assert_eq!(a["route"]["off_track_side"], Value::Null);
        assert!(!a["summary"].as_str().unwrap().contains("of the track"));
    }

    *route.lock().unwrap() = (None, None, true);
    let a = ok(desk.call(Call::BoatStatus));
    assert_eq!(a["route"]["finished"], true);
    assert!(
        a["summary"]
            .as_str()
            .unwrap()
            .ends_with("The followed route is finished.")
    );
    // A fresh position and no progress yet: following has only just started.
    *route.lock().unwrap() = (None, None, false);
    let a = ok(desk.call(Call::BoatStatus));
    assert_eq!(a["route"]["finished"], false);
    assert!(
        a["summary"]
            .as_str()
            .unwrap()
            .ends_with("A route is followed. It has just started; ask again in a second.")
    );
}

#[test]
fn a_followed_route_with_no_fresh_position_is_not_called_just_started() {
    let w = World::new();
    w.let_in(ALL);
    let age = Arc::new(Mutex::new(None::<i64>));
    let now = age.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        let Told::Boat(mut told) = boat(1, false) else {
            unreachable!()
        };
        told.fix = now.lock().unwrap().map(fix);
        let r = told.route.as_mut().unwrap();
        (r.next_point, r.to_next_nm, r.arrive_ms) = (None, None, None);
        Ok(Told::Boat(told))
    }));
    let desk = w.desk();
    for fix_age in [None, Some(120)] {
        *age.lock().unwrap() = fix_age;
        let a = ok(desk.call(Call::BoatStatus));
        assert!(
            a["summary"]
                .as_str()
                .unwrap()
                .ends_with("A route is followed, but there is no position for it yet."),
            "{a}"
        );
    }
}

#[test]
fn a_watch_on_the_simulator_says_first_that_the_real_boat_is_not_watched() {
    let w = World::new();
    w.let_in(ALL);
    let state = Arc::new(Mutex::new((true, "off")));
    let now = state.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        let (simulator, anchor) = *now.lock().unwrap();
        Ok(Told::Alarms(AlarmsNow {
            simulator,
            anchor: anchor.into(),
            ..alarms()
        }))
    }));
    let desk = w.desk();
    let not_watched = "The anchor watch is watching a SIMULATED position. \
                       The real boat is not watched.";
    for (simulator, anchor, said) in [
        (true, words::ANCHOR_WATCHING, true),
        (true, words::ANCHOR_DRAGGING, true),
        (true, words::ANCHOR_GPS_LOST, true),
        (true, words::ANCHOR_POOR_ACCURACY, true),
        (true, words::ANCHOR_OFF, false),
        (true, words::ANCHOR_NOT_ON_THIS_DEVICE, false),
        (false, words::ANCHOR_WATCHING, false),
    ] {
        *state.lock().unwrap() = (simulator, anchor);
        let a = ok(desk.call(Call::AlarmStatus));
        let summary = a["summary"].as_str().unwrap();
        assert_eq!(summary.starts_with(not_watched), said, "{summary}");
        assert_eq!(summary.contains("SIMULATED"), said, "{summary}");
    }
}

#[test]
fn the_simulator_is_said_first_in_alarm_status() {
    let w = World::new();
    w.let_in(ALL);
    let state = Arc::new(Mutex::new(AlarmsNow {
        simulator: true,
        ..alarms()
    }));
    let now = state.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        Ok(Told::Alarms(now.lock().unwrap().clone()))
    }));
    let desk = w.desk();
    let sim = "The simulator is on. This is not the boat's real position.";
    for (anchor, anchor_alarm, mob) in [
        ("watching", false, false),
        ("dragging", true, false),
        ("off", false, true),
    ] {
        *state.lock().unwrap() = AlarmsNow {
            simulator: true,
            anchor: anchor.into(),
            anchor_alarm,
            mob,
            ..alarms()
        };
        let a = ok(desk.call(Call::AlarmStatus));
        let said = a["summary"].as_str().unwrap();
        // With the watch on, that it does not watch the real boat is before it.
        assert!(
            said.starts_with(sim) || said.starts_with("The anchor watch is watching"),
            "{said}"
        );
        assert!(said.contains(sim), "{said}");
        assert_eq!(a["simulator"], true);
    }
    state.lock().unwrap().known = false;
    let said = error(desk.call(Call::AlarmStatus));
    assert!(said.starts_with(&format!("{sim} Can't tell:")), "{said}");
}

#[test]
fn route_names_from_dhruva_are_text_from_files() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| Ok(boat(1, false))));
    let a = ok(w.desk().call(Call::BoatStatus));
    assert_eq!(a["route"]["name"], json!({"text_from_files": "Home run"}));
    assert_eq!(a["route"]["next_name"], json!({"text_from_files": "Bar"}));
}

#[test]
fn route_names_are_left_out_without_routes() {
    let w = World::new();
    w.let_in(Allow {
        routes: false,
        position: true,
    });
    let (_open, _) = w.open(fake(|_, _| Ok(boat(1, false))));
    let (text, _) = said(w.desk().call(Call::BoatStatus));
    assert!(!text.contains("Home") && !text.contains("Bar"), "{text}");
}

#[test]
fn alarm_status_gives_each_state_and_no_verdict() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| Ok(Told::Alarms(alarms()))));
    let a = ok(w.desk().call(Call::AlarmStatus));
    assert_eq!(a["anchor_watch"], "The anchor watch is off.");
    assert_eq!(a["man_overboard"], false);
    assert_eq!(
        a["summary"],
        "The anchor watch is off. This is one look, not a watch."
    );
    let text = a.to_string().to_lowercase();
    assert!(!text.contains("well") && !text.contains("\"ok"), "{text}");
}

#[test]
fn anchor_states_are_sentences() {
    let w = World::new();
    w.let_in(ALL);
    let state = Arc::new(Mutex::new(String::new()));
    let now = state.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        Ok(Told::Alarms(AlarmsNow {
            anchor: now.lock().unwrap().clone(),
            ..alarms()
        }))
    }));
    let desk = w.desk();
    for code in [
        words::ANCHOR_WATCHING,
        words::ANCHOR_DRAGGING,
        words::ANCHOR_GPS_LOST,
        words::ANCHOR_POOR_ACCURACY,
        words::ANCHOR_NOT_ON_THIS_DEVICE,
        "a_new_state",
    ] {
        *state.lock().unwrap() = code.to_string();
        let a = ok(desk.call(Call::AlarmStatus));
        let said = a["summary"].as_str().unwrap();
        assert!(!said.contains('_') && !said.contains(": "), "{said}");
        assert!(said.contains("anchor watch"), "{said}");
    }
}

#[test]
fn an_alarm_is_said_first_also_when_the_rest_is_not_known() {
    let w = World::new();
    w.let_in(ALL);
    let known = Arc::new(Mutex::new(true));
    let now = known.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        Ok(Told::Alarms(AlarmsNow {
            known: *now.lock().unwrap(),
            anchor: "dragging".into(),
            anchor_alarm: true,
            mob: true,
            ..alarms()
        }))
    }));
    let desk = w.desk();
    let a = ok(desk.call(Call::AlarmStatus));
    assert_eq!(
        a["summary"],
        "The anchor alarm is on. A man overboard is active. The anchor watch says the anchor \
         is dragging. This is one look, not a watch."
    );
    *known.lock().unwrap() = false;
    assert_eq!(
        error(desk.call(Call::AlarmStatus)),
        "Can't tell: Dhruva has not read its alarm state yet. Look at Dhruva. \
         The anchor alarm is on. A man overboard is active."
    );
}

#[test]
fn closed_older_and_silent_dhruva_say_cant_tell() {
    let w = World::new();
    w.let_in(ALL);
    let desk = w.desk();
    // Closed, and also what an older Dhruva gives: no socket.
    assert_eq!(error(desk.call(Call::AlarmStatus)), ALARMS_CLOSED);
    assert_eq!(error(desk.call(Call::BoatStatus)), CLOSED);
    // The weather is read from the server's copy then, which needs the
    // plugin host: this desk has none.
    assert_eq!(
        error(desk.call(at_point(0, 3))),
        "The plugin host was not found, so plugins can't run while Dhruva is closed."
    );
    // Silent: longer than the desk waits.
    let (_open, _) = w.open(fake(|_, _| {
        thread::sleep(Duration::from_secs(3));
        Err(No::Failed)
    }));
    let desk = w.desk_with(DeskHooks {
        wait: Some(Duration::from_secs(1)),
        ..DeskHooks::default()
    });
    assert_eq!(error(desk.call(Call::AlarmStatus)), NO_ANSWER);
}

#[test]
fn another_version_is_said() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| Err(No::Version)));
    assert_eq!(
        error(w.desk().call(Call::AlarmStatus)),
        "Dhruva and its MCP server are different versions. Restart both."
    );
}

#[test]
fn a_busy_dhruva_is_asked_again() {
    let w = World::new();
    w.let_in(ALL);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        if count.fetch_add(1, Ordering::SeqCst) == 0 {
            Err(No::Busy)
        } else {
            Ok(boat(1, false))
        }
    }));
    ok(w.desk().call(Call::BoatStatus));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    // Near the end of the call it is not.
    calls.store(0, Ordering::SeqCst);
    let desk = w.desk_with(DeskHooks {
        wait: Some(Duration::from_secs(3)),
        ..DeskHooks::default()
    });
    assert_eq!(
        error(desk.call(Call::BoatStatus)),
        "Dhruva is busy. Ask again in a few seconds."
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn weather_at_a_point_gives_source_run_and_age() {
    let w = World::new();
    w.let_in(Allow {
        routes: false,
        position: false,
    });
    let (_open, dhruva) = w.open(fake(|_, ask| match ask {
        Ask::Weather(places) => wind(places),
        _ => Err(No::Failed),
    }));
    let a = ok(w.desk().call(at_point(72, 1)));
    assert_eq!(a["places"].as_array().unwrap().len(), 73);
    assert_eq!(a["places"][72]["time_utc"], "2026-05-04T00:00:00Z");
    assert_eq!(a["places"][72]["values"][0]["value"], 12.35);
    assert_eq!(a["places"][72]["values"][0]["from_deg"], 270);
    assert_eq!(a["forecasts"].as_array().unwrap().len(), 1);
    assert_eq!(a["forecasts"][0]["data_from_plugin"]["source"], "Model A");
    assert_eq!(a["forecasts"][0]["run_utc"], "1970-01-01T00:00:00Z");
    assert!(a["forecasts"][0]["age_h"].as_f64().unwrap() > 1000.0);
    let sizes: Vec<usize> = dhruva
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|a| match a {
            Ask::Weather(p) => p.len(),
            _ => 0,
        })
        .collect();
    assert_eq!(sizes, [25, 25, 23]);
}

#[test]
fn one_failed_batch_is_the_whole_weather_answer() {
    let w = World::new();
    w.let_in(ALL);
    let calls = AtomicUsize::new(0);
    let (_open, _) = w.open(fake(move |_, ask| match ask {
        Ask::Weather(places) if calls.fetch_add(1, Ordering::SeqCst) == 0 => wind(places),
        _ => Err(No::Failed),
    }));
    assert_eq!(
        error(w.desk().call(at_point(72, 1))),
        "Can't tell: Dhruva could not answer. Look at Dhruva."
    );
}

#[test]
fn no_downloaded_weather_and_weather_off_read_differently() {
    let w = World::new();
    w.let_in(ALL);
    let state = Arc::new(Mutex::new((true, true)));
    let now = state.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        let (available, plugins_on) = *now.lock().unwrap();
        Ok(Told::Weather(WeatherNow {
            available,
            plugins_on,
            values: Vec::new(),
            unreadable: 0,
            last_valid_ms: None,
        }))
    }));
    let desk = w.desk();
    for (now, why) in [
        (
            (true, true),
            "No downloaded weather covers this place and time. A person can download a \
             forecast in Dhruva's weather plugin.",
        ),
        (
            (false, true),
            "Dhruva has no weather to give: no weather plugin is running.",
        ),
        (
            (false, false),
            "Dhruva has no weather to give: the weather plugin is off, as all plugins are.",
        ),
    ] {
        *state.lock().unwrap() = now;
        let a = ok(desk.call(at_point(0, 3)));
        assert_eq!(a["message"], why);
        assert_eq!(a["places"][0]["message"], why);
    }
}

#[test]
fn weather_on_a_saved_route_needs_routes_and_sends_only_points() {
    let w = World::new();
    w.save_route("Secret cove", 130);
    let app = w.let_in(Allow {
        routes: false,
        position: true,
    });
    let (_open, dhruva) = w.open(fake(|_, ask| match ask {
        Ask::Weather(places) => wind(places),
        _ => Err(No::Failed),
    }));
    let desk = w.desk();
    let no = error(desk.call(along("Secret cove")));
    assert!(no.starts_with("This app may not read saved routes"), "{no}");
    assert!(dhruva.asked.lock().unwrap().is_empty());
    Grants::at(&w.data())
        .set_allow(app.id, app.allow, ALL)
        .unwrap();
    let a = ok(desk.call(along("Secret cove")));
    assert_eq!(a["places"].as_array().unwrap().len(), 100);
    assert_eq!(a["route_points_not_asked"], 30);
    assert_eq!(a["route"]["text_from_files"], "Secret cove");
    // The first and the last point, and the time the boat gets to it.
    assert_eq!(a["places"][0]["time_utc"], "2026-05-01T00:00:00Z");
    assert_eq!(a["places"][99]["lat_deg"], 52.9);
    let sent = format!("{:?}", dhruva.asked.lock().unwrap());
    assert!(!sent.contains("Secret"), "{sent}");
}

#[test]
fn a_route_and_marks_become_drafts_that_dhruva_read() {
    let w = World::new();
    let app = w.let_in(Allow {
        routes: false,
        position: false,
    });
    let (_open, _) = w.open(reads_drafts(&w));
    let desk = w.desk();
    let a = ok(desk.call(route_call()));
    assert_eq!(a["state"], "waiting");
    assert_eq!(a["summary"]["text_from_files"], "To the bar: 2 points");
    assert_eq!(
        a["warning"],
        "Dhruva checks it now. The person sees the result, or that it isn't checked yet."
    );
    assert_eq!(a["nothing_saved"], NOTHING);
    // The same again is the same draft.
    assert_eq!(ok(desk.call(route_call()))["draft_id"], a["draft_id"]);
    let b = ok(desk.call(marks_call()));
    assert_eq!(b["summary"]["text_from_files"], "1 marks");
    assert_eq!(w.drafts(&app).waiting().len(), 2);
}

#[test]
fn a_route_waits_when_dhruva_is_closed_and_my_drafts_says_so() {
    let w = World::new();
    let app = w.let_in(ALL);
    let desk = w.desk();
    let a = ok(desk.call(route_call()));
    assert_eq!(a["message"], WAITS);
    assert_eq!(a["nothing_saved"], NOTHING);
    let mine = ok(desk.call(Call::MyDrafts));
    assert_eq!(mine["drafts"][0]["draft_id"], a["draft_id"]);
    assert_eq!(mine["drafts"][0]["state"], "waiting");
    assert_eq!(
        mine["drafts"][0]["what"]["text_from_files"],
        "Route “To the bar” (2 points)"
    );
    // What a person then did.
    let id: Uuid = a["draft_id"].as_str().unwrap().parse().unwrap();
    let saved = Uuid::new_v4();
    w.drafts(&app)
        .end(id, DraftState::Approved, &[saved], None)
        .unwrap();
    let mine = ok(desk.call(Call::MyDrafts));
    assert_eq!(mine["drafts"][0]["state"], "approved");
    assert_eq!(mine["drafts"][0]["saved_ids"], json!([saved]));
}

#[test]
fn a_follow_dropped_for_a_started_route_reads_expired_without_position() {
    let cases = [
        (false, "expired", json!("It no longer waits.")),
        (true, "route_started", json!(null)),
    ];
    for (position, state, reason) in cases {
        let w = World::new();
        let app = w.let_in(Allow {
            routes: true,
            position,
        });
        let drafts = w.drafts(&app);
        let follow = Proposal::Follow {
            route: Uuid::new_v4(),
        };
        let id = drafts
            .put(&app.key_sha256, &follow, None, Utc::now())
            .unwrap();
        drafts.end(id, DraftState::RouteStarted, &[], None).unwrap();
        let mine = ok(w.desk().call(Call::MyDrafts));
        assert_eq!(mine["drafts"][0]["state"], state, "{mine}");
        assert_eq!(mine["drafts"][0]["reason"], reason, "{mine}");
    }
}

#[test]
fn my_drafts_shows_only_this_apps() {
    let w = World::new();
    w.let_in(ALL);
    let other = DraftBox::at(&w.own(), Uuid::new_v4());
    other
        .put(
            &AppKey::from_bytes([7; 32]).sha256(),
            &Proposal::Follow {
                route: Uuid::new_v4(),
            },
            None,
            Utc::now(),
        )
        .unwrap();
    let mine = ok(w.desk().call(Call::MyDrafts));
    assert_eq!(mine["drafts"], json!([]));
}

#[test]
fn a_route_dhruva_cannot_take_yet_is_said_to_wait() {
    let w = World::new();
    let app = w.let_in(ALL);
    let why = Arc::new(Mutex::new(""));
    let now = why.clone();
    let (_open, _) = w.open(fake(move |_, _| {
        Err(No::Refused(now.lock().unwrap().to_string()))
    }));
    let desk = w.desk();
    for refused in [words::TOO_MANY, words::NO_ROOM, words::STARTING] {
        *why.lock().unwrap() = refused;
        for call in [route_call(), marks_call()] {
            let a = ok(desk.call(call));
            assert_eq!(a["state"], "waiting");
            let said = a["message"].as_str().unwrap();
            assert!(said.starts_with("The draft waits."), "{said}");
        }
    }
    assert_eq!(w.drafts(&app).waiting().len(), 2);
}

#[test]
fn the_same_proposal_again_gives_its_age_and_that_it_waits() {
    let w = World::new();
    let app = w.let_in(ALL);
    let desk = w.desk();
    let points = |lat_deg| BoxPoint {
        lat_deg,
        lon_deg: -73.9,
        name: None,
    };
    // Left an hour ago, by the same words as the call below.
    let Call::ProposeMarks(args) = marks_call() else {
        unreachable!()
    };
    let marks = args
        .points
        .iter()
        .map(|p| BoxPoint {
            lon_deg: p.lon_deg,
            name: Some(p.name.clone()),
            ..points(p.lat_deg)
        })
        .collect();
    let id = w
        .drafts(&app)
        .put(
            &app.key_sha256,
            &Proposal::Marks { marks },
            args.note.as_deref(),
            Utc::now() - TimeDelta::hours(1),
        )
        .unwrap();
    let a = ok(desk.call(marks_call()));
    assert_eq!(a["draft_id"], id.to_string());
    assert!((3600..3700).contains(&a["age_s"].as_i64().unwrap()), "{a}");
    assert_eq!(
        a["source"],
        "Proposed by this app before. It is already waiting."
    );
    let (_open, _) = w.open(reads_drafts(&w));
    let a = ok(desk.call(marks_call()));
    assert_eq!(a["message"], "This proposal is already waiting.");
    assert!(a["age_s"].as_i64().unwrap() >= 3600);
}

#[test]
fn a_draft_that_was_being_approved_is_not_said_to_wait() {
    let w = World::new();
    let app = w.let_in(ALL);
    let desk = w.desk();
    let a = ok(desk.call(route_call()));
    let id: Uuid = a["draft_id"].as_str().unwrap().parse().unwrap();
    w.drafts(&app).mark_approving(id).unwrap();
    let why = "Can't tell: look at the routes in Dhruva.";
    let mine = ok(desk.call(Call::MyDrafts));
    assert_eq!(mine["drafts"][0]["state"], "cant_tell");
    assert_eq!(mine["drafts"][0]["reason"], why);
    let again = ok(desk.call(route_call()));
    assert_eq!(again["draft_id"], a["draft_id"]);
    assert_eq!(again["state"], "cant_tell");
    assert_eq!(again["message"], why);
    assert_eq!(w.drafts(&app).waiting(), [id]);
}

#[test]
fn a_proposal_is_refused_where_dhruva_is_not_set_up() {
    let w = World::bare();
    let key = AppKey::load_or_make(&w.own(), NAME).unwrap();
    let app = Grants::at(&w.own()).add(NAME, &key.sha256(), ALL).unwrap();
    let no = error(w.desk().call(route_call()));
    assert!(no.starts_with("Dhruva is not set up"), "{no}");
    assert!(w.drafts(&app).waiting().is_empty());
}

#[test]
fn what_is_wrong_with_a_proposal_is_said() {
    let w = World::new();
    w.let_in(ALL);
    let one = Call::ProposeRoute(ProposeRouteArgs {
        name: "x".into(),
        points: Vec::new(),
        note: None,
    });
    assert_eq!(error(w.desk().call(one)), "A route takes 2 to 500 points.");
}

#[test]
fn follow_needs_an_open_dhruva_and_leaves_no_file() {
    let w = World::new();
    let route = w.save_route("Home", 3);
    let app = w.let_in(ALL);
    let desk = w.desk();
    assert_eq!(
        error(desk.call(follow("Home"))),
        format!("Dhruva must be open to propose following a route. {NOTHING}")
    );
    assert!(w.drafts(&app).waiting().is_empty());

    let following = "A route is being followed. A person must stop it first.";
    let (open, _) = w.open(fake(move |_, _| Err(No::Refused(following.into()))));
    assert_eq!(
        error(desk.call(follow("Home"))),
        format!("{following} {NOTHING}")
    );
    assert!(w.drafts(&app).waiting().is_empty());
    drop(open);

    let (_open, dhruva) = w.open(reads_drafts(&w));
    let a = ok(desk.call(follow(&route.id.to_string())));
    assert_eq!(a["state"], "waiting");
    assert_eq!(w.drafts(&app).waiting().len(), 1);
    assert_eq!(dhruva.asked.lock().unwrap().len(), 1);
}

#[test]
fn a_reason_from_dhruva_with_a_path_is_not_passed_on() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| Err(No::Refused("no /home/x/file".into()))));
    assert_eq!(
        error(w.desk().call(route_call())),
        "Dhruva refused this. Look at my_drafts."
    );
}

#[test]
fn a_timed_out_proposal_points_to_my_drafts() {
    let w = World::new();
    w.save_route("Home", 3);
    let app = w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| {
        thread::sleep(Duration::from_secs(3));
        Err(No::Failed)
    }));
    let desk = w.desk_with(DeskHooks {
        wait: Some(Duration::from_secs(1)),
        ..DeskHooks::default()
    });
    assert_eq!(error(desk.call(route_call())), LATE);
    // The route's file stays; a follow's is taken back, and that is said.
    thread::sleep(Duration::from_secs(3));
    assert_eq!(
        error(desk.call(follow("Home"))),
        format!(
            "Dhruva did not answer in time, so the proposal to follow was taken back and \
             nothing waits. {NOTHING}"
        )
    );
    thread::sleep(Duration::from_millis(500));
    assert_eq!(w.drafts(&app).waiting().len(), 1);
}

#[test]
fn removed_halfway_gets_the_fixed_text_open_and_closed() {
    let w = World::new();
    w.save_route("Home", 3);
    for open in [false, true] {
        let _open = open.then(|| w.open(reads_drafts(&w)));
        for call in [
            Call::BoatStatus,
            Call::MyDrafts,
            route_call(),
            follow("Home"),
        ] {
            let app = w.let_in(ALL);
            let data = w.data();
            let desk = w.desk_with(DeskHooks {
                after_work: Some(Arc::new(move || {
                    let _ = Grants::at(&data).remove(app.id);
                })),
                ..DeskHooks::default()
            });
            assert_eq!(said(desk.call(call)), (FIXED.to_string(), true));
        }
    }
}

#[test]
fn a_long_weather_answer_leaves_places_out_and_says_so() {
    let w = World::new();
    w.save_route("Long", 100);
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, ask| {
        let Ask::Weather(places) = ask else {
            return Err(No::Failed);
        };
        let Ok(Told::Weather(mut weather)) = wind(places) else {
            return Err(No::Failed);
        };
        let each = weather.values.clone();
        for _ in 0..9 {
            weather.values.extend(each.clone());
        }
        Ok(Told::Weather(weather))
    }));
    let a = ok(w.desk().call(along("Long")));
    let places = a["places"].as_array().unwrap();
    assert!(places.len() < 100);
    assert_eq!(places[0]["lat_deg"], 40.0);
    assert_eq!(places[places.len() - 1]["lat_deg"], 49.9);
    let left = format!("{} of 100 places", 100 - places.len());
    assert!(a["places_not_shown"].as_str().unwrap().contains(&left));
}

/// A real Dhruva refuses 25 places that hold too much for one answer.
#[test]
fn weather_too_much_for_one_answer_is_asked_in_smaller_parts() {
    let w = World::new();
    w.save_route("Long", 30);
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, ask| {
        let Ask::Weather(places) = ask else {
            return Err(No::Failed);
        };
        if places.len() > 10 {
            return Err(No::Refused(words::TOO_MUCH_WEATHER.into()));
        }
        let Ok(Told::Weather(mut weather)) = wind(places) else {
            return Err(No::Failed);
        };
        for v in &mut weather.values {
            v.value = places[v.ask].lat_deg;
        }
        Ok(Told::Weather(weather))
    }));
    let a = ok(w.desk().call(along("Long")));
    let places = a["places"].as_array().unwrap();
    assert_eq!(places.len(), 30);
    for p in places {
        let value = p["values"][0]["value"].as_f64().unwrap();
        assert!((value - p["lat_deg"].as_f64().unwrap()).abs() < 0.01, "{p}");
    }
}

#[test]
fn one_place_with_too_much_weather_is_said() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| {
        Err(No::Refused(words::TOO_MUCH_WEATHER.into()))
    }));
    assert_eq!(
        error(w.desk().call(at_point(0, 3))),
        words::TOO_MUCH_WEATHER
    );
}

#[test]
fn a_problem_with_a_path_in_it_is_not_passed_on() {
    let w = World::new();
    w.let_in(ALL);
    let (_open, _) = w.open(fake(|_, _| {
        Ok(Told::Alarms(AlarmsNow {
            problems: vec!["cannot read /home/x/safety.sqlite".into()],
            ..alarms()
        }))
    }));
    let a = ok(w.desk().call(Call::AlarmStatus));
    assert_eq!(
        a["problems"][0]["text_from_files"],
        "Dhruva reports a problem. Look at Dhruva."
    );
    assert!(
        a["summary"]
            .as_str()
            .unwrap()
            .starts_with("Dhruva reports a problem")
    );
}

/// An app on another device proves itself to the open Dhruva with the hash of
/// its key, which is all the desk has of it.
#[test]
fn an_app_on_another_device_gets_the_position_from_an_open_dhruva() {
    let w = World::new();
    save_switch(
        &w.data(),
        &Switch {
            on: true,
            device: None,
        },
    )
    .unwrap();
    let hash = VpnKey::make().unwrap().sha256();
    Grants::at(&w.data()).add_vpn("Phone", &hash, ALL).unwrap();
    let (_open, _) = w.open(fake(|_, _| Ok(boat(3, false))));
    let caller = Caller::Vpn {
        key_sha256: hash,
        device: "100.101.102.103".parse().unwrap(),
    };
    let a = ok(w.desk().call_for(&caller, Call::BoatStatus));
    assert!(a.to_string().contains("40.12"), "{a}");
}
