// SPDX-License-Identifier: GPL-3.0-or-later

//! Checking a route against the charts, and its distances and times.

use chrono::Duration;
use dhruva_core::{LatLon, M_PER_NM, bearing_deg, distance_nm};
use dhruva_engine::EngineError;
use dhruva_engine::plugins::chart_query::BASE_MAP_BERTH_MIN_M;
use dhruva_engine::store::Store;
use dhruva_plugin_protocol::{
    ChartOptions, ChartSegment, LatLon as WireLatLon, SegmentClass, SegmentResult,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::saved::all;
use super::{
    Answer, Ctx, DEPTH_NOTE, FromFiles, Gaps, NAVIGATION, NOTHING_SAVED, Point, Pos, ROUTES_OFF,
    ToolError, degrees, from_files, gaps, nm, pos, round, text, time_arg, utc,
};
use crate::reader::SafetyFrom;

const MAX_POINTS: usize = 500;
const MIN_SPEED_KN: f64 = 0.1;
const MAX_SPEED_KN: f64 = 100.0;
/// The deepest water that can be asked for, and the widest clearance.
const MAX_MIN_DEPTH_M: f64 = 1000.0;
const MAX_CLEARANCE_M: f64 = 5000.0;
/// The most leg numbers named in the first line.
const MAX_NAMED_LEGS: usize = 10;

/// Which route: `{"saved": "name or id"}` or `{"points": [...]}`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RouteRef {
    /// A route saved in Dhruva, by its name or its id.
    Saved(String),
    /// The points of a route in order, 2 to 500 of them.
    Points(Vec<Point>),
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckRouteArgs {
    /// The route to check.
    pub route: RouteRef,
    /// The least depth wanted, in metres of chart depth. Default: the person's safety depth.
    #[serde(default)]
    pub min_depth_m: Option<f64>,
    /// How far to stay from land and dangers, in metres. Default 0.
    #[serde(default)]
    pub clearance_m: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RouteTimesArgs {
    /// The route to time.
    pub route: RouteRef,
    /// Speed over the ground in knots, 0.1 to 100.
    pub speed_kn: f64,
    /// When the route starts, as a UTC time like 2026-05-01T09:30:00Z. Default now.
    #[serde(default)]
    pub start_utc: Option<String>,
}

struct Route {
    name: Option<String>,
    points: Vec<LatLon>,
}

fn saved_route(s: &Store, wanted: &str) -> Result<Vec<dhruva_engine::Route>, EngineError> {
    if let Ok(id) = Uuid::parse_str(wanted) {
        match s.get_route(id) {
            Err(EngineError::NotFound) => {}
            route => return Ok(vec![route?]),
        }
    }
    let lower = wanted.to_lowercase();
    all(|from, n| s.list_routes_page(from, n))?
        .into_iter()
        .filter(|r| r.name.to_lowercase() == lower)
        // Two are enough to know the name is not one route's.
        .take(2)
        .map(|r| s.get_route(r.id))
        .collect()
}

/// The points of `route`, each a place on Earth.
fn resolve(ctx: &Ctx, route: RouteRef) -> Result<Route, ToolError> {
    let (name, points) = match route {
        RouteRef::Points(points) => (None, points),
        RouteRef::Saved(wanted) => {
            if !ctx.allow.routes {
                return Err(ToolError::NotAllowed(ROUTES_OFF));
            }
            let saved = ctx
                .saved
                .filter(|s| s.exists())
                .ok_or_else(|| ToolError::BadInput(NOTHING_SAVED.into()))?;
            let mut found = saved.read(|s| saved_route(s, &wanted))?;
            if found.len() > 1 {
                return Err(ToolError::BadInput(
                    "More than one saved route has that name. Give its id, from routes.".into(),
                ));
            }
            let route = found
                .pop()
                .ok_or_else(|| ToolError::BadInput("No saved route has that name or id.".into()))?;
            let points = route
                .points
                .iter()
                .map(|w| Point {
                    lat_deg: w.pos.lat,
                    lon_deg: w.pos.lon,
                })
                .collect();
            (Some(route.name), points)
        }
    };
    if !(2..=MAX_POINTS).contains(&points.len()) {
        return Err(ToolError::BadInput(format!(
            "A route needs 2 to {MAX_POINTS} points. This one has {}.",
            points.len()
        )));
    }
    let points = points
        .iter()
        .enumerate()
        .map(|(i, p)| p.check(&format!("Point {}", i + 1)))
        .collect::<Result<_, _>>()?;
    Ok(Route { name, points })
}

#[derive(Serialize)]
struct Leg {
    leg: usize,
    from: Pos,
    to: Pos,
    result: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_bad_point: Option<Pos>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_bad_point_note: Option<String>,
    base_map_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_map_note: Option<&'static str>,
}

#[derive(Serialize)]
struct Checked {
    summary: String,
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    route: Option<FromFiles>,
    min_depth_m: f64,
    min_depth_from: &'static str,
    clearance_m: f64,
    legs: Vec<Leg>,
    #[serde(flatten)]
    gaps: Gaps,
    note: &'static str,
}

/// "Leg 3 crosses land." or "Legs 1 and 3 cross land."
fn sentence(legs: &[usize], one: &str, many: &str) -> String {
    if let [leg] = legs {
        return format!("Leg {leg} {one}.");
    }
    let mut names: Vec<String> = legs
        .iter()
        .take(MAX_NAMED_LEGS)
        .map(usize::to_string)
        .collect();
    let rest = legs.len() - names.len();
    if rest > 0 {
        names.push(format!("{rest} more"));
    }
    let last = names.pop().unwrap_or_default();
    format!("Legs {} and {last} {many}.", names.join(", "))
}

/// A depth or distance asked for, in metres, as it was used: up to 4
/// decimals, at least 1.
fn as_used(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0');
    if text.ends_with('.') {
        format!("{text}0")
    } else {
        text.to_string()
    }
}

/// What the check was asked, to word its findings.
#[derive(Clone, Copy)]
struct Asked {
    min_depth_m: f64,
    clearance_m: f64,
}

impl Asked {
    /// What one leg, and several, do to get this result; none for clear.
    /// With a clearance a leg need not cross what it is faulted for.
    fn fault(self, class: SegmentClass, base_map_only: bool) -> Option<(String, String)> {
        let near = |within: &str, what: &str| {
            (
                format!("crosses or comes within {within} of {what}"),
                format!("cross or come within {within} of {what}"),
            )
        };
        let clearance = format!("{} m", as_used(self.clearance_m));
        let close = self.clearance_m > 0.0;
        let water = format!(
            "a danger or water shallower than {} m",
            as_used(self.min_depth_m)
        );
        Some(match class {
            // The base map is coarse: the engine keeps well off its land.
            SegmentClass::Land if base_map_only => {
                let berth = if self.clearance_m > BASE_MAP_BERTH_MIN_M {
                    clearance
                } else {
                    format!("{} nm", BASE_MAP_BERTH_MIN_M / M_PER_NM)
                };
                near(&berth, "land on the coarse base map")
            }
            SegmentClass::Land if close => near(&clearance, "land"),
            SegmentClass::Land => ("crosses land".into(), "cross land".into()),
            SegmentClass::Shallow if close => near(&clearance, &water),
            SegmentClass::Shallow => (format!("has {water}"), format!("have {water}")),
            SegmentClass::Unknown if close => near(&clearance, "water with no chart depths"),
            SegmentClass::Unknown => (
                "has water with no chart depths".into(),
                "have water with no chart depths".into(),
            ),
            SegmentClass::Clear => return None,
        })
    }
}

/// The first line: what could not be read, then the worst there is.
fn summary(results: &[SegmentResult], asked: Asked, missing: bool, skipped: bool) -> String {
    let of = |class, base: Option<bool>| -> Option<String> {
        let legs: Vec<usize> = results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.class == class && base.is_none_or(|b| r.base_map_only == b))
            .map(|(i, _)| i + 1)
            .collect();
        let (one, many) = asked.fault(class, base == Some(true))?;
        (!legs.is_empty()).then(|| sentence(&legs, &one, &many))
    };
    // Charted land and the base map's are worded apart.
    let land: Vec<String> = [false, true]
        .into_iter()
        .filter_map(|base| of(SegmentClass::Land, Some(base)))
        .collect();
    let worst = (!land.is_empty())
        .then(|| land.join(" "))
        .or_else(|| of(SegmentClass::Shallow, None))
        .or_else(|| of(SegmentClass::Unknown, None));
    let mut line = Vec::new();
    if missing {
        line.push("A chart folder is missing. No leg is called clear.".to_string());
    }
    if skipped {
        line.push("Some charts could not be read.".to_string());
    }
    match worst {
        Some(worst) => line.push(worst),
        None if !missing => line.push(format!(
            "All legs are clear of land, dangers and water shallower than \
             {} m on the charts read.",
            as_used(asked.min_depth_m)
        )),
        None => {}
    }
    line.join(" ")
}

pub fn check_route(ctx: &Ctx, args: CheckRouteArgs) -> Result<Answer, ToolError> {
    let route = resolve(ctx, args.route)?;
    let in_range = |v: f64, max: f64, name: &str| {
        if (0.0..=max).contains(&v) {
            Ok(v)
        } else {
            Err(ToolError::BadInput(format!("{name} must be 0 to {max}.")))
        }
    };
    let (min_depth_m, min_depth_from) = match args.min_depth_m {
        Some(v) => (
            in_range(v, MAX_MIN_DEPTH_M, "min_depth_m")?,
            "Asked for in this call.",
        ),
        None => (
            ctx.reader.safety_depth_m(),
            match ctx.reader.safety_from() {
                SafetyFrom::Saved => "The safety depth in Dhruva's saved chart settings.",
                SafetyFrom::Default => {
                    "Dhruva's default safety depth, because the person has not saved one."
                }
                SafetyFrom::Unreadable => {
                    "Dhruva's default safety depth: the one the person saved could not be \
                     read. It may have been deeper."
                }
            },
        ),
    };
    let clearance_m = in_range(
        args.clearance_m.unwrap_or(0.0),
        MAX_CLEARANCE_M,
        "clearance_m",
    )?;
    let wire = |p: LatLon| WireLatLon {
        lat_deg: p.lat,
        lon_deg: p.lon,
    };
    let segments: Vec<ChartSegment> = route
        .points
        .windows(2)
        .map(|w| ChartSegment {
            from: wire(w[0]),
            to: wire(w[1]),
        })
        .collect();
    let engine = ctx.reader.engine_id();
    let mut results = ctx.reader.check(
        &segments,
        &ChartOptions {
            min_depth_m,
            clearance_m,
        },
    )?;
    if results.len() != segments.len() {
        return Err(ToolError::Failed("the chart check was not complete".into()));
    }
    let gaps = gaps(ctx.reader, engine)?;
    let missing = !gaps.missing_chart_folders.is_empty();
    // Before clear legs are taken back below: they have nothing to name.
    let asked = Asked {
        min_depth_m,
        clearance_m,
    };
    let summary = summary(&results, asked, missing, !gaps.skipped_charts.is_empty());
    if missing {
        // What is not there may hold a danger.
        for r in &mut results {
            if r.class == SegmentClass::Clear {
                r.class = SegmentClass::Unknown;
            }
        }
    }
    let legs = results
        .iter()
        .zip(route.points.windows(2))
        .enumerate()
        .map(|(i, (r, w))| Leg {
            leg: i + 1,
            from: pos(w[0]),
            to: pos(w[1]),
            result: match r.class {
                SegmentClass::Land => "land",
                SegmentClass::Shallow => "shallow",
                SegmentClass::Unknown => "unknown",
                SegmentClass::Clear => "clear",
            },
            first_bad_point: r.first_fail.map(|p| {
                pos(LatLon {
                    lat: p.lat_deg,
                    lon: p.lon_deg,
                })
            }),
            first_bad_point_note: r
                .first_fail
                .and(asked.fault(r.class, r.base_map_only))
                .map(|(one, _)| format!("First point where this leg {one}.")),
            base_map_only: r.base_map_only,
            base_map_note: r
                .base_map_only
                .then_some("Checked only on the coarse base map: no chart with depths here."),
        })
        .collect();
    text(&Checked {
        summary,
        source: "The charts on this computer, checked by Dhruva.",
        route: route.name.as_deref().map(from_files),
        min_depth_m: round(min_depth_m, 4),
        min_depth_from,
        clearance_m: round(clearance_m, 4),
        legs,
        gaps,
        note: DEPTH_NOTE,
    })
}

#[derive(Serialize)]
struct Timed {
    leg: usize,
    from: Pos,
    to: Pos,
    distance_nm: f64,
    /// True; none for a leg of no length.
    bearing_deg: Option<u16>,
    arrive_utc: String,
}

#[derive(Serialize)]
struct RouteTimes {
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    route: Option<FromFiles>,
    speed_kn: f64,
    start_utc: String,
    legs: Vec<Timed>,
    total_nm: f64,
    arrive_utc: String,
    assumes: &'static str,
    note: &'static str,
}

pub fn route_times(ctx: &Ctx, args: RouteTimesArgs) -> Result<Answer, ToolError> {
    let route = resolve(ctx, args.route)?;
    let speed_kn = args.speed_kn;
    if !(MIN_SPEED_KN..=MAX_SPEED_KN).contains(&speed_kn) {
        return Err(ToolError::BadInput(format!(
            "speed_kn must be {MIN_SPEED_KN} to {MAX_SPEED_KN}."
        )));
    }
    let start = match &args.start_utc {
        Some(t) => time_arg(t, "start_utc")?,
        None => ctx.now,
    };
    let mut total_nm = 0.0;
    let mut arrive = start;
    let mut legs = Vec::new();
    for (i, w) in route.points.windows(2).enumerate() {
        let d = distance_nm(w[0], w[1]);
        total_nm += d;
        // From the start, so that rounding does not add up.
        arrive = Duration::try_milliseconds((total_nm / speed_kn * 3_600_000.0).round() as i64)
            .and_then(|t| start.checked_add_signed(t))
            .ok_or_else(|| ToolError::BadInput("start_utc is too far off.".into()))?;
        legs.push(Timed {
            leg: i + 1,
            from: pos(w[0]),
            to: pos(w[1]),
            distance_nm: nm(d),
            bearing_deg: (d > 0.0).then(|| degrees(bearing_deg(w[0], w[1]))),
            arrive_utc: utc(arrive),
        });
    }
    text(&RouteTimes {
        source: "Worked out by Dhruva from the points and the speed.",
        route: route.name.as_deref().map(from_files),
        speed_kn,
        start_utc: utc(start),
        legs,
        total_nm: nm(total_nm),
        arrive_utc: utc(arrive),
        assumes: "A steady speed over the ground. Tides, currents, wind and stops are not counted. \
                  Bearings are true, at the start of each leg.",
        note: NAVIGATION,
    })
}
