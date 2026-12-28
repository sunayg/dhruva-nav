// SPDX-License-Identifier: GPL-3.0-or-later

//! Checking a route against the charts, and its distances and times.

use chrono::Duration;
use dhruva_core::{LatLon, bearing_deg, distance_nm};
use dhruva_engine::EngineError;
use dhruva_engine::route_check::{Asked, all_clear, findings_and_gaps, folders_missing};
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
pub(super) const MIN_SPEED_KN: f64 = 0.1;
pub(super) const MAX_SPEED_KN: f64 = 100.0;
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

pub(super) struct Route {
    pub(super) name: Option<String>,
    pub(super) points: Vec<LatLon>,
}

pub(super) fn saved_route(
    s: &Store,
    wanted: &str,
) -> Result<Vec<dhruva_engine::Route>, EngineError> {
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
pub(super) fn resolve(ctx: &Ctx, route: RouteRef) -> Result<Route, ToolError> {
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

/// The first line: the worst there is and what could not be read, in the
/// order of a draft's findings. `everywhere`: an unread chart may lie
/// anywhere. All legs are never called clear with a chart unread.
fn summary(
    results: &[SegmentResult],
    asked: Asked,
    missing: &[FromFiles],
    skipped: bool,
    everywhere: bool,
) -> String {
    let mut gaps = Vec::new();
    if !missing.is_empty() {
        let names = missing.iter().map(|m| m.text_from_files.as_str());
        gaps.push(folders_missing(names));
    }
    if everywhere && missing.is_empty() {
        gaps.push("Some charts could not be read. No leg is called clear.".to_string());
    } else if skipped {
        gaps.push("Some charts could not be read.".to_string());
    }
    // Only the worst kind is told here: the legs hold the rest.
    let worst = [
        SegmentClass::Land,
        SegmentClass::Shallow,
        SegmentClass::Unknown,
    ]
    .into_iter()
    .find(|class| results.iter().any(|r| r.class == *class));
    let Some(worst) = worst else {
        if missing.is_empty() && !skipped && !everywhere {
            return all_clear(asked);
        }
        return gaps.join(" ");
    };
    let mut only = results.to_vec();
    for r in &mut only {
        if r.class != worst {
            r.class = SegmentClass::Clear;
        }
    }
    findings_and_gaps(&only, asked, MAX_NAMED_LEGS, &gaps, everywhere).join(" ")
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
    // Before `gaps`, which refuses if the engine has been replaced.
    let everywhere = ctx.reader.chart_unread_everywhere();
    let gaps = gaps(ctx.reader, engine)?;
    let missing = !gaps.missing_chart_folders.is_empty();
    // Before clear legs are taken back below: they have nothing to name.
    let asked = Asked {
        min_depth_m,
        clearance_m,
    };
    let skipped = !gaps.skipped_charts.is_empty();
    let summary = summary(
        &results,
        asked,
        &gaps.missing_chart_folders,
        skipped,
        everywhere,
    );
    if missing || everywhere {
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
        .map(|(i, (r, w))| {
            // A chart that may lie anywhere was not read: not known is all
            // there is to say, and not that there are no depths.
            let unread = everywhere && r.class == SegmentClass::Unknown;
            Leg {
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
                first_bad_point_note: r.first_fail.and(asked.fault(r.class, r.base_map_only)).map(
                    |(one, _)| {
                        let one = if unread { "can't be checked" } else { &one };
                        format!("First point where this leg {one}.")
                    },
                ),
                base_map_only: r.base_map_only,
                base_map_note: r.base_map_only.then_some(if unread {
                    "This leg can't be checked."
                } else {
                    "Checked only on the coarse base map: no chart with depths here."
                }),
            }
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
