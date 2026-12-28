// SPDX-License-Identifier: GPL-3.0-or-later

//! The MCP server's seven tools for an open Dhruva against the real desk and
//! a real engine, so that both say and look for the same words.

use std::thread;
use std::time::{Duration, Instant};

use dhruva_ai_tools::desk::{Call, Desk, DeskConfig, Reply};
use dhruva_ai_tools::gate::{Allow, AppKey, Grants};
use dhruva_ai_tools::reader::ReaderConfig;
use dhruva_ai_tools::tools::{
    Answer, MarkPoint, Point, ProposeFollowArgs, ProposeMarksArgs, ProposeRouteArgs, RoutePoint,
    RouteRef, WeatherArgs,
};
use dhruva_core::LatLon;
use dhruva_engine::{DraftKind, Engine, FixSource, PositionFix, Route, SimConfig, Waypoint};
use dhruva_plugin_protocol::FieldQuantity;
use serde_json::Value;
use tempfile::TempDir;
use uuid::Uuid;

use crate::connected_apps::ConnectedApps;
use crate::live_desk::tests::{WAIT, open_engine, publish};

const NAME: &str = "Test app";
const NOTHING: &str = "Nothing is saved or started until a person approves it in Dhruva.";
const HERE: LatLon = LatLon {
    lat: 15.4,
    lon: 73.8,
};

fn said(desk: &Desk, call: Call) -> (String, bool) {
    let Reply { answer, is_error } = desk.call(call);
    let Answer::Text(text) = answer else {
        panic!("{answer:?}");
    };
    (text, is_error)
}

fn ok(desk: &Desk, call: Call) -> Value {
    let (text, is_error) = said(desk, call);
    assert!(!is_error, "{text}");
    serde_json::from_str(&text).unwrap()
}

fn error(desk: &Desk, call: Call) -> String {
    let (text, is_error) = said(desk, call);
    assert!(is_error, "{text}");
    text
}

/// Ask until `wanted` accepts the answer.
fn until(desk: &Desk, call: Call, wanted: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        let (text, is_error) = said(desk, call.clone());
        let value = serde_json::from_str(&text).ok();
        match value.filter(|v| !is_error && wanted(v)) {
            Some(v) => return v,
            None => assert!(start.elapsed() < WAIT, "{text}"),
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn route_call(name: &str) -> Call {
    Call::ProposeRoute(ProposeRouteArgs {
        name: name.into(),
        points: [15.41, 15.5]
            .map(|lat_deg| RoutePoint {
                lat_deg,
                lon_deg: 73.7,
                name: None,
            })
            .to_vec(),
        note: None,
    })
}

fn marks_call() -> Call {
    Call::ProposeMarks(ProposeMarksArgs {
        points: vec![MarkPoint {
            lat_deg: 15.4,
            lon_deg: 73.7,
            name: "Rock".into(),
        }],
        note: None,
    })
}

fn follow_call() -> Call {
    Call::ProposeFollow(ProposeFollowArgs {
        route: "Harbour Bay".into(),
        note: None,
    })
}

fn weather_call() -> Call {
    Call::Weather(WeatherArgs {
        point: Some(Point {
            lat_deg: 15.4,
            lon_deg: 73.8,
        }),
        ..WeatherArgs::default()
    })
}

fn save_route(e: &Engine) {
    let waypoint = |name: &str, lat| Waypoint {
        id: Uuid::new_v4(),
        name: name.to_string(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    e.save_route(&Route {
        id: Uuid::new_v4(),
        name: "Harbour Bay".to_string(),
        points: vec![waypoint("Start", 15.41), waypoint("Bay", 15.5)],
    })
    .unwrap();
}

/// The line of `my_drafts` for the draft `id`.
fn draft(desk: &Desk, id: &Value) -> Value {
    let mine = ok(desk, Call::MyDrafts);
    let lines = mine["drafts"].as_array().unwrap();
    let line = lines.iter().find(|l| l["draft_id"] == *id);
    line.unwrap_or_else(|| panic!("{mine}")).clone()
}

/// Approve the waiting draft of `kind`, as the app's button does.
fn approve(e: &Engine, apps: &ConnectedApps, kind: DraftKind) {
    let summary = e.draft_summaries().into_iter().find(|d| d.kind == kind);
    let id = summary.unwrap().id;
    e.approve_draft(id, e.draft(id).unwrap().hash).unwrap();
    apps.flush();
}

#[test]
fn the_seven_tools_against_a_real_dhruva() {
    let tmp = TempDir::new().unwrap();
    let (data, own) = (tmp.path().join("data"), tmp.path().join("own"));
    let engine = open_engine(&data);
    save_route(&engine);
    let key = AppKey::load_or_make(&own, NAME).unwrap();
    let all = Allow {
        routes: true,
        position: true,
    };
    Grants::at(&data).add(NAME, &key.sha256(), all).unwrap();
    let desk = Desk::new(DeskConfig {
        name: Some(NAME.into()),
        dhruva_data: data.clone(),
        reader: ReaderConfig {
            own_dir: own.clone(),
            dhruva_data: Some(data.clone()),
            charts: Vec::new(),
            tides: Vec::new(),
            plugin_host: None,
        },
    })
    .unwrap();

    // Closed: no Dhruva has the socket yet.
    assert_eq!(
        error(&desk, Call::BoatStatus),
        "Can't tell: Dhruva is not open on this computer, or needs an update."
    );
    // The weather is read from the server's copy then: this desk has no
    // plugin host.
    assert_eq!(
        error(&desk, weather_call()),
        "The plugin host was not found, so plugins can't run while Dhruva is closed."
    );
    assert!(error(&desk, Call::AlarmStatus).contains("This does not mean that all is well."));
    let marks = ok(&desk, marks_call());
    assert_eq!(
        marks["message"],
        "The draft waits. A person sees it when Dhruva next opens on this computer."
    );
    assert!(error(&desk, follow_call()).starts_with("Dhruva must be open"));
    assert_eq!(draft(&desk, &marks["draft_id"])["state"], "waiting");

    // Open, with no position and no anchor watch.
    let apps = ConnectedApps::with_own_dir(&data, Some(own));
    apps.attach(&engine);
    apps.sync();
    let boat = ok(&desk, Call::BoatStatus);
    assert_eq!(
        boat["summary"],
        "Can't tell where the boat is: Dhruva has no position."
    );
    let alarms = ok(&desk, Call::AlarmStatus);
    assert_eq!(alarms["anchor_watch"], "The anchor watch is off.");
    assert_eq!(
        alarms["summary"],
        "The anchor watch is off. This is one look, not a watch."
    );
    assert_eq!(
        ok(&desk, weather_call())["message"],
        "Dhruva has no weather to give: the weather plugin is off, as all plugins are."
    );
    let along = Call::Weather(WeatherArgs {
        route: Some(RouteRef::Saved("Harbour Bay".into())),
        speed_kn: Some(5.0),
        ..WeatherArgs::default()
    });
    assert_eq!(
        ok(&desk, along)["message"],
        "Dhruva has no weather to give: the weather plugin is off, as all plugins are."
    );
    // The marks made while it was closed now wait in Dhruva.
    until(&desk, Call::MyDrafts, |_| {
        !engine.draft_summaries().is_empty()
    });

    // Armed.
    engine.set_boat_gps(true).unwrap();
    engine.push_fix(PositionFix {
        pos: HERE,
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: chrono::Utc::now(),
        source: FixSource::Device,
    });
    engine.arm_anchor(Some(HERE), 30.0).unwrap();
    let alarms = until(&desk, Call::AlarmStatus, |a| a["anchor_radius_m"] == 30.0);
    assert_eq!(
        alarms["anchor_watch"],
        "The anchor watch is on and watching."
    );
    assert_eq!(alarms["anchor_alarm"], false);
    let boat = ok(&desk, Call::BoatStatus);
    assert_eq!(boat["position"]["lat_deg"], 15.4);
    assert_eq!(boat["simulator"], false);

    // Man overboard: said, and no following is proposed.
    engine.mark_mob();
    let alarms = until(&desk, Call::AlarmStatus, |a| a["man_overboard"] == true);
    assert!(
        alarms["summary"]
            .as_str()
            .unwrap()
            .starts_with("A man overboard is active.")
    );
    assert_eq!(
        error(&desk, follow_call()),
        format!("A man overboard alarm is active. A person must clear it first. {NOTHING}")
    );
    engine.clear_mob().unwrap();
    engine.disarm_anchor().unwrap();

    // A route: proposed, approved in Dhruva, and said so.
    let route = ok(&desk, route_call("To the bar"));
    assert!(
        route["summary"]["text_from_files"]
            .as_str()
            .unwrap()
            .starts_with("New route")
    );
    assert_eq!(draft(&desk, &route["draft_id"])["state"], "waiting");
    approve(&engine, &apps, DraftKind::Route);
    let line = draft(&desk, &route["draft_id"]);
    assert_eq!(line["state"], "approved");
    let saved = engine.list_routes().unwrap();
    let saved = saved.iter().find(|r| r.name == "To the bar").unwrap();
    assert_eq!(line["saved_ids"][0], saved.id.to_string());

    // Following: proposed and approved, then refused while following.
    let follow = ok(&desk, follow_call());
    assert!(
        follow["summary"]["text_from_files"]
            .as_str()
            .unwrap()
            .starts_with("Start following")
    );
    assert!(follow["warning"].is_string());
    approve(&engine, &apps, DraftKind::StartRoute);
    assert_eq!(draft(&desk, &follow["draft_id"])["state"], "approved");
    let boat = until(&desk, Call::BoatStatus, |b| b["route"].is_object());
    assert_eq!(boat["route"]["name"]["text_from_files"], "Harbour Bay");
    let before = ok(&desk, Call::MyDrafts)["drafts"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(
        error(&desk, follow_call()),
        format!("A route is being followed. A person must stop it first. {NOTHING}")
    );
    let after = ok(&desk, Call::MyDrafts)["drafts"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(before, after);

    // The simulator is said first.
    engine.set_simulator(Some(SimConfig {
        start: HERE,
        sog_kn: 5.0,
        cog_deg: 0.0,
    }));
    let boat = until(&desk, Call::BoatStatus, |b| b["simulator"] == true);
    assert!(
        boat["summary"]
            .as_str()
            .unwrap()
            .starts_with("The simulator is on. This is not the boat's real position.")
    );
    let alarms = until(&desk, Call::AlarmStatus, |a| a["simulator"] == true);
    assert!(
        alarms["summary"]
            .as_str()
            .unwrap()
            .starts_with("The simulator is on.")
    );

    drop(apps);
    assert!(error(&desk, Call::AlarmStatus).starts_with("Can't tell:"));
}

/// The largest weather question a route makes, at the desk's real limit.
#[test]
fn weather_along_25_points_with_two_winds_waves_and_current_is_whole() {
    let tmp = TempDir::new().unwrap();
    let (data, own) = (tmp.path().join("data"), tmp.path().join("own"));
    let engine = open_engine(&data);
    let now_ms = chrono::Utc::now().timestamp_millis() - 3_600_000;
    for (source, quantity) in [
        ("first model", FieldQuantity::WindMps),
        ("second model", FieldQuantity::WindMps),
        ("waves", FieldQuantity::WaveHeightM),
        ("tidal model", FieldQuantity::CurrentMps),
    ] {
        publish(&engine, source, quantity, now_ms);
    }
    let points = (0..25).map(|i| Waypoint {
        id: Uuid::new_v4(),
        name: format!("P{i}"),
        pos: LatLon {
            lat: 15.0 + f64::from(i) * 0.02,
            lon: 73.0,
        },
        sym: None,
        note: None,
        created: None,
        eta: None,
    });
    engine
        .save_route(&Route {
            id: Uuid::new_v4(),
            name: "Long way".to_string(),
            points: points.collect(),
        })
        .unwrap();
    let key = AppKey::load_or_make(&own, NAME).unwrap();
    let all = Allow {
        routes: true,
        position: true,
    };
    Grants::at(&data).add(NAME, &key.sha256(), all).unwrap();
    let desk = Desk::new(DeskConfig {
        name: Some(NAME.into()),
        dhruva_data: data.clone(),
        reader: ReaderConfig {
            own_dir: own.clone(),
            dhruva_data: Some(data.clone()),
            charts: Vec::new(),
            tides: Vec::new(),
            plugin_host: None,
        },
    })
    .unwrap();
    let apps = ConnectedApps::with_own_dir(&data, Some(own));
    apps.attach(&engine);
    apps.sync();
    let weather = ok(
        &desk,
        Call::Weather(WeatherArgs {
            route: Some(RouteRef::Saved("Long way".into())),
            speed_kn: Some(5.0),
            ..WeatherArgs::default()
        }),
    );
    let places = weather["places"].as_array().unwrap();
    assert_eq!(places.len(), 25);
    assert!(
        places
            .iter()
            .all(|p| p["values"].as_array().unwrap().len() == 4),
        "{weather}"
    );
    assert!(weather.get("places_not_shown").is_none(), "{weather}");
}
