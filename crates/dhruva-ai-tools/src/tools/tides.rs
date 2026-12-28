// SPDX-License-Identifier: GPL-3.0-or-later

//! Tide and current stations near a point, and one station's day.

use chrono::{DateTime, FixedOffset, NaiveDate, Offset, SecondsFormat, TimeZone, Utc};
use chrono_tz::Tz;
use dhruva_core::{Bounds, LatLon, distance_nm};
use dhruva_engine::{EngineError, Prediction, StationInfo};
use dhruva_tides::{EventKind, StationKind, resolve_zone};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{
    Answer, Ctx, FromFiles, NAVIGATION, Point, Pos, TideGaps, ToolError, degrees, from_files,
    height_m, library_station_id, nm, pos, round, station_id, text, tide_gaps, utc,
};

const MAX_STATIONS: usize = 5;
/// A station farther than this is not "near".
const NEAR_NM: f64 = 50.0;
/// Every third point of a prediction: 30 minutes.
const EVERY: usize = 3;
const SOURCE: &str = "Predictions from the tide data in Dhruva. Weather is not included.";

/// Give either a point, to list stations near it, or a station id, for one day.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TidesArgs {
    /// A station_id from an earlier answer, to get one day.
    #[serde(default)]
    pub station_id: Option<String>,
    /// A position, to list the nearest stations.
    #[serde(default)]
    pub point: Option<Point>,
    /// The day, as YYYY-MM-DD in the station's own time. Default today. Only with station_id.
    #[serde(default)]
    pub date: Option<String>,
}

#[derive(Serialize)]
struct Station {
    station_id: String,
    #[serde(flatten)]
    name: FromFiles,
    kind: &'static str,
    #[serde(flatten)]
    at: Pos,
    #[serde(skip_serializing_if = "Option::is_none")]
    distance_nm: Option<f64>,
}

fn kind(k: StationKind) -> &'static str {
    match k {
        StationKind::Tide => "tide",
        StationKind::Current => "current",
    }
}

fn station(s: &StationInfo, from: Option<LatLon>) -> Station {
    Station {
        station_id: station_id(&s.id.0),
        name: from_files(&s.name),
        kind: kind(s.kind),
        at: pos(s.pos),
        distance_nm: from.map(|p| nm(distance_nm(p, s.pos))),
    }
}

#[derive(Serialize)]
struct Near {
    source: &'static str,
    stations: Vec<Station>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
    #[serde(flatten)]
    gaps: TideGaps,
    note: &'static str,
}

/// The box that holds everything within [`NEAR_NM`] of `p`.
fn around(p: LatLon) -> Bounds {
    let lat = NEAR_NM / 60.0;
    // Longitude degrees are shortest at the edge nearest a pole.
    let cos = (p.lat.abs() + lat).min(90.0).to_radians().cos();
    let lon = (lat / cos.max(1e-6)).min(180.0);
    Bounds {
        south: p.lat - lat,
        west: p.lon - lon,
        north: p.lat + lat,
        east: p.lon + lon,
    }
}

fn near(ctx: &Ctx, p: LatLon) -> Result<Answer, ToolError> {
    let mut found: Vec<(f64, StationInfo)> = ctx
        .reader
        .list_stations(around(p), usize::MAX)?
        .into_iter()
        .map(|s| (distance_nm(p, s.pos), s))
        .filter(|(d, _)| *d <= NEAR_NM)
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let stations: Vec<Station> = found
        .iter()
        .take(MAX_STATIONS)
        .map(|(_, s)| station(s, Some(p)))
        .collect();
    text(&Near {
        source: SOURCE,
        message: stations.is_empty().then_some("No station near here."),
        stations,
        gaps: tide_gaps(ctx.reader),
        note: NAVIGATION,
    })
}

#[derive(Serialize)]
struct Times {
    time_utc: String,
    time_local: String,
}

fn times(t_s: i64, zone: Tz) -> Option<Times> {
    let t: DateTime<Utc> = DateTime::from_timestamp(t_s, 0)?;
    let offset: FixedOffset = zone.offset_from_utc_datetime(&t.naive_utc()).fix();
    Some(Times {
        time_utc: utc(t),
        time_local: t
            .with_timezone(&offset)
            .to_rfc3339_opts(SecondsFormat::Secs, false),
    })
}

#[derive(Serialize)]
struct Height {
    #[serde(flatten)]
    at: Times,
    height_m: f64,
}

#[derive(Serialize)]
struct Flow {
    #[serde(flatten)]
    at: Times,
    speed_kn: f64,
    direction_deg: Option<u16>,
}

#[derive(Serialize)]
struct Event {
    event: &'static str,
    #[serde(flatten)]
    at: Times,
    #[serde(skip_serializing_if = "Option::is_none")]
    height_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    speed_kn: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    direction_deg: Option<u16>,
}

#[derive(Serialize)]
struct Day {
    source: &'static str,
    station: Station,
    date: String,
    time_zone: FromFiles,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_zone_note: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    datum: Option<&'static str>,
    events: Vec<Event>,
    /// Every 30 minutes, for a tide station.
    #[serde(skip_serializing_if = "Option::is_none")]
    heights: Option<Vec<Height>>,
    /// Every 30 minutes, for a current station. Directions are true, towards.
    #[serde(skip_serializing_if = "Option::is_none")]
    currents: Option<Vec<Flow>>,
    #[serde(flatten)]
    gaps: TideGaps,
    note: &'static str,
}

/// The way the water goes at a current of `v` knots.
fn direction(info: &StationInfo, v: f64) -> Option<u16> {
    if v >= 0.0 {
        info.flood_dir_deg
    } else {
        info.ebb_dir_deg
    }
    .map(degrees)
}

fn unknown_station(ctx: &Ctx, e: EngineError) -> ToolError {
    match e {
        EngineError::NotFound => {
            let gaps = tide_gaps(ctx.reader);
            let mut text =
                "No station has that station_id. Ask with a point to find stations.".to_string();
            if !gaps.missing_tide_files.is_empty() || !gaps.tide_files_not_loaded.is_empty() {
                text.push_str(" Some tide files could not be read.");
            }
            ToolError::BadInput(text)
        }
        e => e.into(),
    }
}

fn day(ctx: &Ctx, id: &str, date: Option<&str>) -> Result<Answer, ToolError> {
    let date = date
        .map(|d| {
            NaiveDate::parse_from_str(d, "%Y-%m-%d")
                .map_err(|_| ToolError::BadInput("date must be like 2026-05-01.".into()))
        })
        .transpose()?;
    let id = &library_station_id(ctx.reader, id)?;
    let unknown = |e| unknown_station(ctx, e);
    let predict = |from, to| ctx.reader.prediction(id, from, to).map_err(unknown);
    let date = match date {
        Some(d) => d,
        // Today where the station is.
        None => {
            let p = predict(ctx.now, ctx.now + chrono::Duration::seconds(1))?;
            let zone = resolve_zone(&p.info.zone).unwrap_or(Tz::UTC);
            ctx.now.with_timezone(&zone).date_naive()
        }
    };
    let (from, to) = ctx.reader.station_day(id, date).map_err(unknown)?;
    let Prediction {
        info,
        points,
        events,
        ..
    } = predict(from, to)?;
    let zone = resolve_zone(&info.zone);
    let tz = zone.unwrap_or(Tz::UTC);
    let current = info.kind == StationKind::Current;
    let samples = points
        .iter()
        .step_by(EVERY)
        .filter(|(t, _)| *t < to.timestamp())
        .filter(|(_, v)| v.is_finite());
    let events = events
        .iter()
        .filter(|e| e.t_s < to.timestamp())
        .filter_map(|e| {
            let speed = current.then(|| round(e.value.abs(), 1));
            Some(Event {
                event: match e.kind {
                    EventKind::High => "high water",
                    EventKind::Low => "low water",
                    EventKind::Slack => "slack water",
                    EventKind::MaxFlood => "maximum flood",
                    EventKind::MaxEbb => "maximum ebb",
                },
                at: times(e.t_s, tz)?,
                height_m: (!current).then(|| height_m(e.value)),
                speed_kn: speed,
                direction_deg: match e.kind {
                    EventKind::MaxFlood => info.flood_dir_deg.map(degrees),
                    EventKind::MaxEbb => info.ebb_dir_deg.map(degrees),
                    _ => None,
                },
            })
        })
        .collect();
    let heights = (!current).then(|| {
        samples
            .clone()
            .filter_map(|&(t, v)| {
                Some(Height {
                    at: times(t, tz)?,
                    height_m: height_m(v),
                })
            })
            .collect()
    });
    let currents = current.then(|| {
        samples
            .filter_map(|&(t, v)| {
                Some(Flow {
                    at: times(t, tz)?,
                    speed_kn: round(v.abs(), 1),
                    direction_deg: direction(&info, v),
                })
            })
            .collect()
    });
    text(&Day {
        source: SOURCE,
        station: station(&info, None),
        date: date.to_string(),
        time_zone: from_files(&info.zone),
        time_zone_note: zone
            .is_none()
            .then_some("The station's time zone is not known: local times are UTC."),
        datum: (!current).then_some(
            "Heights are above the station's own datum, which may differ from the chart's. \
             The tide data does not name it.",
        ),
        events,
        heights,
        currents,
        gaps: tide_gaps(ctx.reader),
        note: NAVIGATION,
    })
}

pub fn tides(ctx: &Ctx, args: TidesArgs) -> Result<Answer, ToolError> {
    match (args.station_id, args.point) {
        (Some(id), None) => day(ctx, &id, args.date.as_deref()),
        (None, Some(p)) => {
            if args.date.is_some() {
                return Err(ToolError::BadInput("date needs a station_id.".into()));
            }
            near(ctx, p.check("point")?)
        }
        _ => Err(ToolError::BadInput(
            "Give a point or a station_id, one of the two.".into(),
        )),
    }
}
