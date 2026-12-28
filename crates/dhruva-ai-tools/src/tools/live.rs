// SPDX-License-Identifier: GPL-3.0-or-later

//! What only an open Dhruva knows: where the boat is, the alarms and the
//! downloaded weather. When it can't be asked, or does not answer, the answer
//! is "can't tell": never an empty or a calm one.

use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use dhruva_core::{LatLon, distance_nm};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::plugins::{INCOMPLETE, age_h, closed_line, either, freshness};
use super::route::{MAX_SPEED_KN, MIN_SPEED_KN, resolve};
use super::{
    Answer, Ctx, Dhruva, FromFiles, NAVIGATION, Point, Pos, RouteRef, ToolError, clean, degrees,
    from_files, is_cut, json, nm, pos, round, text, time_arg, utc,
};
use crate::live::words::{
    ANCHOR_DRAGGING, ANCHOR_GPS_LOST, ANCHOR_NOT_ON_THIS_DEVICE, ANCHOR_OFF, ANCHOR_POOR_ACCURACY,
    ANCHOR_WATCHING, MAX_WEATHER_ASKS, MAX_WEATHER_BYTES, TOO_MUCH_WEATHER,
};
use crate::live::{
    AlarmsNow, Ask, No, Reached, RouteNow, Told, WeatherAsk, WeatherValue, ask_dhruva_by_hash,
};

const LIVE_OFF: &str = "This app may not read the boat's position or alarms. \
     A person can allow position in Dhruva, under Settings › Connected apps.";
pub(super) const CLOSED: &str =
    "Can't tell: Dhruva is not open on this computer, or needs an update.";
const ALARMS_CLOSED: &str = "Can't tell: Dhruva is not open on this computer, or needs an update. \
     This does not mean that all is well. Look at Dhruva.";
pub(crate) const NO_ANSWER: &str = "Can't tell: Dhruva did not answer in time. Look at Dhruva.";
const BUSY: &str = "Dhruva is busy. Ask again in a few seconds.";
const VERSIONS: &str = "Dhruva and its MCP server are different versions. Restart both.";
const COULD_NOT: &str = "Can't tell: Dhruva could not answer. Look at Dhruva.";
const NOT_ALLOWED: &str = "Dhruva did not allow this. Ask again.";
macro_rules! simulator {
    () => {
        "The simulator is on. This is not the boat's real position."
    };
}
const SIMULATOR: &str = simulator!();
macro_rules! unknown {
    () => {
        "Can't tell: Dhruva has not read its alarm state yet. Look at Dhruva."
    };
}
const UNKNOWN: &str = unknown!();
const SIMULATED_WATCH: &str =
    "The anchor watch is watching a SIMULATED position. The real boat is not watched.";
const UNKNOWN_ANCHOR: &str = concat!(unknown!(), " The anchor alarm is on.");
const UNKNOWN_MOB: &str = concat!(unknown!(), " A man overboard is active.");
const UNKNOWN_BOTH: &str = concat!(
    unknown!(),
    " The anchor alarm is on. A man overboard is active."
);
const SIM_UNKNOWN: &str = concat!(simulator!(), " ", unknown!());
const SIM_UNKNOWN_ANCHOR: &str = concat!(simulator!(), " ", unknown!(), " The anchor alarm is on.");
const SIM_UNKNOWN_MOB: &str = concat!(simulator!(), " ", unknown!(), " A man overboard is active.");
const SIM_UNKNOWN_BOTH: &str = concat!(
    simulator!(),
    " ",
    unknown!(),
    " The anchor alarm is on. A man overboard is active."
);
const ASK_AGAIN: &str = "Dhruva was opened or closed meanwhile. Ask again.";
const NO_WEATHER: &str = "No downloaded weather covers this place and time. \
     A person can download a forecast in Dhruva's weather plugin.";
const WEATHER_OFF: &str =
    "Dhruva has no weather to give: the weather plugin is off, as all plugins are.";
const NONE_RUNNING: &str = "Dhruva has no weather to give: no weather plugin is running.";
const ONE_OF: &str = "Give a point or a route, one of the two.";
const POINT_ONLY: &str = "hours and step_h are for a point only.";
const ROUTE_ONLY: &str = "speed_kn is for a route only.";
const NEEDS_SPEED: &str = "A route needs speed_kn.";
const HOURS: &str = "hours must be 0 to 72.";
const STEP: &str = "step_h must be 1 to 72.";

/// The texts of this file that may reach an AI app.
pub(crate) const TEXTS: &[&str] = &[
    CLOSED,
    ALARMS_CLOSED,
    NO_ANSWER,
    BUSY,
    VERSIONS,
    COULD_NOT,
    NOT_ALLOWED,
    UNKNOWN,
    UNKNOWN_ANCHOR,
    UNKNOWN_MOB,
    UNKNOWN_BOTH,
    SIM_UNKNOWN,
    SIM_UNKNOWN_ANCHOR,
    SIM_UNKNOWN_MOB,
    SIM_UNKNOWN_BOTH,
    ONE_OF,
    POINT_ONLY,
    ROUTE_ONLY,
    NEEDS_SPEED,
    HOURS,
    STEP,
];

const SOURCE: &str = "Dhruva, open on this computer, read now.";
const ONE_LOOK: &str = "This is one look, not a watch.";
/// The engine's own limit for an old fix (`signal.rs`).
const OLD_S: i64 = 30;
/// The most places and times of one answer.
const MAX_ASKS: usize = 100;
const PATH_PROBLEM: &str = "Dhruva reports a problem. Look at Dhruva.";
const MAX_HOURS: u32 = 72;
const RETRY: Duration = Duration::from_millis(500);
/// Asking a busy Dhruva again ends this long before the call does.
const RETRY_END: Duration = Duration::from_secs(5);
/// Kept back from the call, so that "no answer" still reaches the app.
const MARGIN: Duration = Duration::from_millis(500);

/// For the tools that take no arguments.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArgs {}

/// Give a point or a route.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WeatherArgs {
    /// The place to read the forecast at.
    #[serde(default)]
    pub point: Option<Point>,
    /// Or a route, to read it at each point at the time the boat gets there.
    #[serde(default)]
    pub route: Option<RouteRef>,
    /// The first time, as a UTC time like 2026-05-01T09:30:00Z. Default now.
    #[serde(default)]
    pub time_utc: Option<String>,
    /// For a point: how many hours on from time_utc, 0 to 72. Default 0.
    #[serde(default)]
    pub hours: Option<u32>,
    /// For a point: hours between two times, 1 to 72. Default 3.
    #[serde(default)]
    pub step_h: Option<u32>,
    /// For a route: speed over the ground in knots, 0.1 to 100.
    #[serde(default)]
    pub speed_kn: Option<f64>,
}

/// One question to Dhruva. A busy Dhruva is asked again while there is time.
pub(super) fn ask(d: &Dhruva, what: &Ask) -> Reached {
    let left = d.until.saturating_duration_since(Instant::now());
    let end = d.until - MARGIN.min(left / 4);
    loop {
        let got = ask_dhruva_by_hash(d.data, d.app.id, &d.app.key_sha256, what, end);
        let again = d
            .until
            .checked_sub(RETRY_END)
            .is_some_and(|last| Instant::now() + RETRY <= last);
        if got != Reached::No(No::Busy) || !again {
            return got;
        }
        thread::sleep(RETRY);
    }
}

/// The answer to a question that only reads, or why there is none.
fn read(ctx: &Ctx, what: Ask, closed: &str) -> Result<Told, ToolError> {
    let Some(d) = &ctx.dhruva else {
        return Err(ToolError::NotReady(closed.to_string()));
    };
    told(ask(d, &what), closed)
}

/// What Dhruva told, or why it told nothing.
pub(super) fn told(reached: Reached, closed: &str) -> Result<Told, ToolError> {
    let cant = |why: &str| ToolError::NotReady(why.to_string());
    Err(match reached {
        Reached::Told(told) => return Ok(told),
        Reached::Closed => cant(closed),
        Reached::NoAnswer => cant(NO_ANSWER),
        Reached::No(No::Busy) => cant(BUSY),
        Reached::No(No::NotAllowed) => ToolError::NotAllowed(NOT_ALLOWED),
        Reached::No(No::Version) => cant(VERSIONS),
        Reached::No(No::Refused(why)) => ToolError::Refused(why),
        Reached::No(No::Plugin(why)) => ToolError::Plugin(why),
        Reached::No(No::Failed) => cant(COULD_NOT),
    })
}

fn time_of(ms: i64) -> Option<String> {
    DateTime::from_timestamp_millis(ms).map(utc)
}

/// How far off the track, and on which side: none when on it or unknown.
fn off_track(r: &RouteNow) -> (Option<f64>, Option<&'static str>) {
    let off_nm = r.off_track_nm.map(|x| nm(x.abs()));
    let side = r
        .off_track_nm
        .filter(|_| off_nm.is_some_and(|off| off > 0.0))
        .map(|x| if x > 0.0 { "right" } else { "left" });
    (off_nm, side)
}

/// The followed route in words. No names: those are text from files.
/// `fresh`: there is a position that is not old.
fn progress_words(r: &RouteNow, fresh: bool) -> String {
    if r.finished {
        return "The followed route is finished.".to_string();
    }
    let Some(next) = r.next_point else {
        // Progress is worked out at the next position after following starts.
        return if fresh {
            "A route is followed. It has just started; ask again in a second."
        } else {
            "A route is followed, but there is no position for it yet."
        }
        .to_string();
    };
    let mut words = format!("Following a route: next is point {next} of {}", r.points);
    if let Some(away) = r.to_next_nm {
        words += &format!(", {} nm away", nm(away));
    }
    words += ".";
    let (off_nm, side) = off_track(r);
    if let (Some(off), Some(side)) = (off_nm, side) {
        words += &format!(" The boat is {off} nm {side} of the track.");
    }
    if let Some(t) = r.arrive_ms.and_then(time_of) {
        words += &format!(" At this speed it reaches that point at {t}.");
    }
    words
}

/// "40 seconds", "14 minutes", "3 hours".
pub(super) fn how_long(seconds: i64) -> String {
    let (n, unit) = match seconds {
        ..60 => (seconds, "second"),
        60..7200 => (seconds / 60, "minute"),
        _ => (seconds / 3600, "hour"),
    };
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {unit}{s}")
}

#[derive(Serialize)]
struct Progress {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<FromFiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_name: Option<FromFiles>,
    next_point: Option<usize>,
    points: usize,
    to_next_nm: Option<f64>,
    bearing_deg: Option<u16>,
    off_track_nm: Option<f64>,
    off_track_side: Option<&'static str>,
    next_arrive_utc: Option<String>,
    finished: bool,
}

#[derive(Serialize)]
struct Boat {
    summary: String,
    source: &'static str,
    position: Option<Pos>,
    age_s: Option<i64>,
    accuracy_m: Option<f64>,
    sog_kn: Option<f64>,
    cog_deg: Option<u16>,
    simulator: bool,
    route: Option<Progress>,
    note: &'static str,
}

pub fn boat_status(ctx: &Ctx) -> Result<Answer, ToolError> {
    if !ctx.allow.position {
        return Err(ToolError::NotAllowed(LIVE_OFF));
    }
    let Told::Boat(boat) = read(ctx, Ask::Boat, CLOSED)? else {
        return Err(ToolError::NotReady(NO_ANSWER.into()));
    };
    let mut first = Vec::new();
    if boat.simulator {
        first.push(SIMULATOR.to_string());
    }
    match &boat.fix {
        Some(f) if f.age_s > OLD_S => first.push(format!(
            "No new position for {}. The boat may have moved.",
            how_long(f.age_s)
        )),
        Some(f) => first.push(format!("Position from {} ago.", how_long(f.age_s.max(0)))),
        None => first.push("Can't tell where the boat is: Dhruva has no position.".to_string()),
    }
    if let Some(r) = &boat.route {
        let fresh = boat.fix.as_ref().is_some_and(|f| f.age_s <= OLD_S);
        first.push(progress_words(r, fresh));
    }
    // Names are for an app that may read routes.
    let name = |n: &Option<String>| n.as_deref().filter(|_| ctx.allow.routes).map(from_files);
    let fix = boat.fix.as_ref();
    text(&Boat {
        summary: first.join(" "),
        source: SOURCE,
        position: fix.map(|f| {
            pos(LatLon {
                lat: f.lat_deg,
                lon: f.lon_deg,
            })
        }),
        age_s: fix.map(|f| f.age_s),
        accuracy_m: fix.and_then(|f| f.accuracy_m).map(|v| round(v, 1)),
        sog_kn: fix.and_then(|f| f.sog_kn).map(|v| round(v, 1)),
        cog_deg: fix.and_then(|f| f.cog_deg).map(degrees),
        simulator: boat.simulator,
        route: boat.route.as_ref().map(|r| Progress {
            name: name(&r.name),
            next_name: name(&r.next_name),
            next_point: r.next_point,
            points: r.points,
            to_next_nm: r.to_next_nm.map(nm),
            bearing_deg: r.bearing_deg.map(degrees),
            off_track_nm: off_track(r).0,
            off_track_side: off_track(r).1,
            next_arrive_utc: r.arrive_ms.and_then(time_of),
            finished: r.finished,
        }),
        note: NAVIGATION,
    })
}

#[derive(Serialize)]
struct Alarms {
    summary: String,
    source: &'static str,
    anchor_watch: String,
    simulator: bool,
    anchor_alarm: bool,
    anchor_distance_m: Option<f64>,
    anchor_radius_m: Option<f64>,
    man_overboard: bool,
    man_overboard_sounding: bool,
    man_overboard_elapsed_s: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<FromFiles>,
    note: &'static str,
}

/// Every state as it is. Nothing here sums them up.
fn alarms(a: AlarmsNow) -> Result<Answer, ToolError> {
    if !a.known {
        // Still never silent about an alarm that is on.
        let why = match (a.anchor_alarm, a.mob) {
            (false, false) => [UNKNOWN, SIM_UNKNOWN],
            (true, false) => [UNKNOWN_ANCHOR, SIM_UNKNOWN_ANCHOR],
            (false, true) => [UNKNOWN_MOB, SIM_UNKNOWN_MOB],
            (true, true) => [UNKNOWN_BOTH, SIM_UNKNOWN_BOTH],
        }[usize::from(a.simulator)];
        return Err(ToolError::NotReady(why.into()));
    }
    let watch = match a.anchor.as_str() {
        ANCHOR_OFF => "The anchor watch is off.",
        ANCHOR_WATCHING => "The anchor watch is on and watching.",
        ANCHOR_DRAGGING => "The anchor watch says the anchor is dragging.",
        ANCHOR_GPS_LOST => "The anchor watch has lost the GPS.",
        ANCHOR_POOR_ACCURACY => "The anchor watch has a GPS position too poor to trust.",
        ANCHOR_NOT_ON_THIS_DEVICE => "The anchor watch cannot run on this device.",
        _ => "Can't tell how the anchor watch stands. Look at Dhruva.",
    };
    let mut first = Vec::new();
    if a.simulator {
        if !matches!(a.anchor.as_str(), ANCHOR_OFF | ANCHOR_NOT_ON_THIS_DEVICE) {
            first.push(SIMULATED_WATCH);
        }
        first.push(SIMULATOR);
    }
    if a.anchor_alarm {
        first.push("The anchor alarm is on.");
    }
    if a.mob {
        first.push("A man overboard is active.");
    }
    if !a.problems.is_empty() {
        first.push("Dhruva reports a problem: see problems.");
    }
    first.push(watch);
    first.push(ONE_LOOK);
    text(&Alarms {
        summary: first.join(" "),
        source: SOURCE,
        anchor_watch: watch.to_string(),
        simulator: a.simulator,
        anchor_alarm: a.anchor_alarm,
        anchor_distance_m: a.anchor_distance_m.map(|v| round(v, 1)),
        anchor_radius_m: a.anchor_radius_m.map(|v| round(v, 1)),
        man_overboard: a.mob,
        man_overboard_sounding: a.mob_sounding,
        man_overboard_elapsed_s: a.mob_elapsed_s,
        // The engine's words may hold paths: the person reads those in Dhruva.
        problems: a
            .problems
            .iter()
            .map(|p| {
                let path = p.contains(['/', '\\']);
                from_files(if path { PATH_PROBLEM } else { p })
            })
            .collect(),
        note: NAVIGATION,
    })
}

pub fn alarm_status(ctx: &Ctx) -> Result<Answer, ToolError> {
    if !ctx.allow.position {
        return Err(ToolError::NotAllowed(LIVE_OFF));
    }
    match read(ctx, Ask::Alarms, ALARMS_CLOSED)? {
        Told::Alarms(a) => alarms(a),
        _ => Err(ToolError::NotReady(NO_ANSWER.into())),
    }
}

/// At most `keep` (2 or more) of `all`, spread evenly, both ends included.
fn spread<T>(all: Vec<T>, keep: usize) -> Vec<T> {
    let n = all.len();
    if n <= keep {
        return all;
    }
    let mut next = 0;
    all.into_iter()
        .enumerate()
        .filter(|(i, _)| {
            let wanted = next < keep && *i == next * (n - 1) / (keep - 1);
            next += usize::from(wanted);
            wanted
        })
        .map(|(_, v)| v)
        .collect()
}

/// Where and when to read the weather.
struct Places {
    route: Option<String>,
    speed_kn: Option<f64>,
    asks: Vec<WeatherAsk>,
    /// Points of a long route that are not asked about.
    left_out: usize,
}

fn places(ctx: &Ctx, args: WeatherArgs) -> Result<Places, ToolError> {
    let bad = |why: &str| Err(ToolError::BadInput(why.to_string()));
    let start = match &args.time_utc {
        Some(t) => time_arg(t, "time_utc")?,
        None => ctx.now,
    };
    let at = |p: LatLon, t: DateTime<Utc>| WeatherAsk {
        lat_deg: p.lat,
        lon_deg: p.lon,
        time_ms: t.timestamp_millis(),
    };
    match (args.point, args.route) {
        (Some(point), None) => {
            if args.speed_kn.is_some() {
                return bad(ROUTE_ONLY);
            }
            let point = point.check("point")?;
            let hours = args.hours.unwrap_or(0);
            let step = args.step_h.unwrap_or(3);
            if hours > MAX_HOURS {
                return bad(HOURS);
            }
            if !(1..=MAX_HOURS).contains(&step) {
                return bad(STEP);
            }
            let asks = (0..=hours)
                .step_by(step as usize)
                .map(|h| at(point, start + TimeDelta::hours(h.into())))
                .collect();
            Ok(Places {
                route: None,
                speed_kn: None,
                asks,
                left_out: 0,
            })
        }
        (None, Some(route)) => {
            if args.hours.is_some() || args.step_h.is_some() {
                return bad(POINT_ONLY);
            }
            let route = resolve(ctx, route)?;
            let Some(speed_kn) = args.speed_kn else {
                return bad(NEEDS_SPEED);
            };
            if !(MIN_SPEED_KN..=MAX_SPEED_KN).contains(&speed_kn) {
                return Err(ToolError::BadInput(format!(
                    "speed_kn must be {MIN_SPEED_KN} to {MAX_SPEED_KN}."
                )));
            }
            let mut sailed_nm = 0.0;
            let mut all = Vec::new();
            for (i, p) in route.points.iter().enumerate() {
                if i > 0 {
                    sailed_nm += distance_nm(route.points[i - 1], *p);
                }
                let t = TimeDelta::try_milliseconds(
                    (sailed_nm / speed_kn * 3_600_000.0).round() as i64
                )
                .and_then(|t| start.checked_add_signed(t))
                .ok_or_else(|| ToolError::BadInput("time_utc is too far off.".into()))?;
                all.push(at(*p, t));
            }
            let n = all.len();
            let asks = spread(all, MAX_ASKS);
            Ok(Places {
                route: route.name,
                speed_kn: Some(speed_kn),
                left_out: n - asks.len(),
                asks,
            })
        }
        _ => bad(ONE_OF),
    }
}

/// The plugin's own words for where a forecast is from.
#[derive(Serialize)]
pub(super) struct Source {
    source: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    text_cut: bool,
}

impl Source {
    pub(super) fn new(source: &str) -> Source {
        Source {
            source: clean(source),
            text_cut: is_cut(source),
        }
    }
}

#[derive(Serialize)]
struct Forecast {
    data_from_plugin: Source,
    run_utc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    age_h: Option<f64>,
}

#[derive(Serialize)]
struct Value {
    what: String,
    value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    from_deg: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    towards_deg: Option<u16>,
    level: String,
    /// Index into `forecasts`.
    forecast: usize,
}

#[derive(Serialize)]
struct Place {
    #[serde(flatten)]
    at: Pos,
    time_utc: Option<String>,
    values: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
}

#[derive(Serialize)]
struct Weather {
    /// The age of the forecasts first, and what is wrong with them.
    #[serde(skip_serializing_if = "String::is_empty")]
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    route: Option<FromFiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    speed_kn: Option<f64>,
    forecasts: Vec<Forecast>,
    places: Vec<Place>,
    #[serde(skip_serializing_if = "Option::is_none")]
    route_points_not_asked: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    places_not_shown: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    forecasts_not_read: Option<String>,
    note: &'static str,
}

pub fn weather(ctx: &Ctx, args: WeatherArgs) -> Result<Answer, ToolError> {
    let asked = places(ctx, args)?;
    let mut values: Vec<WeatherValue> = Vec::new();
    let mut unreadable = 0;
    // Why there is none to give, when there is none.
    let mut off = None;
    let mut last_valid_ms = None;
    // Whether the first part came from the copy, and when it was read.
    let mut from_copy: Option<Option<DateTime<Utc>>> = None;
    // Where each part begins, and the part. The next one is at the end.
    let mut parts: Vec<(usize, &[WeatherAsk])> = asked
        .asks
        .chunks(MAX_WEATHER_ASKS)
        .enumerate()
        .map(|(n, part)| (n * MAX_WEATHER_ASKS, part))
        .rev()
        .collect();
    while let Some((first, batch)) = parts.pop() {
        // Any failure is the whole answer: a part would look like all of it.
        let got = match either(ctx, Ask::Weather(batch.to_vec())) {
            // Too much for one answer: ask for each half.
            Err(ToolError::Refused(why)) if why == TOO_MUCH_WEATHER && batch.len() > 1 => {
                let half = batch.len() / 2;
                parts.push((first + half, &batch[half..]));
                parts.push((first, &batch[..half]));
                continue;
            }
            got => got?,
        };
        let (got, taken) = got;
        // Part from Dhruva and part from the copy would read as one look.
        if from_copy.is_some_and(|before| before.is_some() != taken.is_some()) {
            return Err(ToolError::NotReady(ASK_AGAIN.into()));
        }
        from_copy = Some(taken);
        let Told::Weather(got) = got else {
            return Err(ToolError::NotReady(NO_ANSWER.into()));
        };
        // The same run may be counted by every batch.
        unreadable = unreadable.max(got.unreadable);
        last_valid_ms = last_valid_ms.max(got.last_valid_ms);
        if !got.available {
            off = Some(if got.plugins_on {
                NONE_RUNNING
            } else {
                WEATHER_OFF
            });
            continue;
        }
        for mut v in got.values {
            if v.ask >= batch.len() {
                return Err(ToolError::NotReady(COULD_NOT.into()));
            }
            v.ask += first;
            values.push(v);
        }
    }

    let mut forecasts: Vec<(String, i64)> = Vec::new();
    let mut places: Vec<Place> = asked
        .asks
        .iter()
        .map(|a| Place {
            at: pos(LatLon {
                lat: a.lat_deg,
                lon: a.lon_deg,
            }),
            time_utc: time_of(a.time_ms),
            values: Vec::new(),
            message: None,
        })
        .collect();
    let none = values.is_empty();
    let why_none = off.unwrap_or(NO_WEATHER);
    for v in values {
        let run = (v.source, v.run_ms);
        let forecast = forecasts.iter().position(|f| *f == run).unwrap_or_else(|| {
            forecasts.push(run);
            forecasts.len() - 1
        });
        places[v.ask].values.push(Value {
            what: clean(&v.what),
            value: round(v.value, 2),
            from_deg: v.from_deg.map(degrees),
            towards_deg: v.towards_deg.map(degrees),
            level: clean(&v.level),
            forecast,
        });
    }
    for p in &mut places {
        p.message = p.values.is_empty().then_some(why_none);
    }
    let now_ms = Utc::now().timestamp_millis();
    let runs: Vec<i64> = forecasts.iter().map(|(_, run_ms)| *run_ms).collect();
    let mut summary = from_copy
        .flatten()
        .map(closed_line)
        .into_iter()
        .collect::<Vec<_>>();
    summary.extend(freshness(now_ms, &runs, last_valid_ms));
    if from_copy.flatten().is_some() && ctx.reader.forecasts_incomplete() {
        summary.push(INCOMPLETE.to_string());
    }
    let mut answer = Weather {
        summary: summary.join(" "),
        message: none.then_some(why_none),
        source: "Weather already downloaded into Dhruva on this computer. \
                 It is a forecast, not a measurement.",
        route: asked.route.as_deref().map(from_files),
        speed_kn: asked.speed_kn,
        forecasts: forecasts
            .into_iter()
            .map(|(source, run_ms)| Forecast {
                data_from_plugin: Source::new(&source),
                run_utc: time_of(run_ms),
                age_h: age_h(now_ms, run_ms),
            })
            .collect(),
        places,
        places_not_shown: None,
        route_points_not_asked: (asked.left_out > 0).then_some(asked.left_out),
        forecasts_not_read: (unreadable > 0).then(|| {
            format!("{unreadable} downloaded forecasts could not be read. There may be more.")
        }),
        note: NAVIGATION,
    };
    // Rather fewer places, and said, than no answer at all.
    let all = answer.places.len();
    let mut got = json(&answer)?;
    while got.len() > MAX_WEATHER_BYTES && answer.places.len() > 2 {
        let keep = (answer.places.len() * 3 / 4).max(2);
        answer.places = spread(std::mem::take(&mut answer.places), keep);
        answer.places_not_shown = Some(format!(
            "The answer was too long, so {} of {all} places or times are left out. \
             Ask about fewer to see them.",
            all - answer.places.len()
        ));
        got = json(&answer)?;
    }
    Ok(Answer::Text(got))
}
