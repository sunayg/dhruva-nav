// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin for route drafts with named points. `run-command("go")`
//! proposes one route for a whole trip: a start, a via point (no name), a
//! stop with a note and times, and a finish. `eta-before-1970`,
//! `eta-after-9999` and `off-globe` propose a route with one bad value; the
//! host refuses each with `invalid-input` and nothing is sent.

use dhruva_plugin_sdk::dhruva::plugin::route_drafts::RoutePoint;
use dhruva_plugin_sdk::prelude::*;

struct RouteDrafter;

fn point(lat_deg: f64, name: Option<&str>, note: Option<&str>, eta_ms: Option<i64>) -> RoutePoint {
    RoutePoint {
        at: LatLon {
            lat_deg,
            lon_deg: -20.0,
        },
        name: name.map(str::to_string),
        note: note.map(str::to_string),
        eta_ms,
    }
}

fn trip(bad: Option<&str>) -> Vec<RoutePoint> {
    let mut points = vec![
        point(40.0, Some("Start"), None, Some(1_800_000_000_000)),
        point(41.0, None, None, None),
        point(
            42.0,
            Some("Horta"),
            Some("Horta, stop 12 h, leave Wed 07:00"),
            Some(1_800_086_400_000),
        ),
        point(43.0, Some("Finish"), None, Some(1_800_172_800_000)),
    ];
    match bad {
        Some("eta-before-1970") => points[3].eta_ms = Some(-1),
        Some("eta-after-9999") => points[3].eta_ms = Some(253_402_300_800_000),
        Some("off-globe") => points[3].at.lat_deg = 95.0,
        _ => {}
    }
    points
}

impl Guest for RouteDrafter {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let cmd = |name: &str| CommandInfo {
            name: name.to_string(),
            title: name.to_string(),
            effect: EffectClass::Proposes,
            is_job: false,
            takes_position: false,
        };
        Ok(Offers {
            commands: vec![
                cmd("go"),
                cmd("eta-before-1970"),
                cmd("eta-after-9999"),
                cmd("off-globe"),
            ],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        let bad = (name != "go").then_some(name.as_str());
        match route_drafts::propose_route("Atlantic", &trip(bad), Some("2 days, 1 stop")) {
            Ok(id) => Ok(Value::Text(id)),
            Err(e) => Err(format!("{e:?}")),
        }
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(RouteDrafter);
