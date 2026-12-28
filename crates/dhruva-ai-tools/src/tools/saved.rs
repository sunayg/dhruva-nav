// SPDX-License-Identifier: GPL-3.0-or-later

//! Saved routes, marks and tracks, and places by name.

use dhruva_core::{Bounds, LatLon, distance_nm};
use dhruva_engine::store::Store;
use dhruva_engine::{EngineError, StationInfo, Waypoint};
use dhruva_tides::StationKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Answer, Ctx, FromFiles, NAVIGATION, NOTHING_SAVED, POSITION_OFF, Point, Pos, ROUTES_OFF,
    TideGaps, ToolError, WORLD, from_files, nm, pos, station_id, text, tide_gaps, time_arg, utc,
};

const MAX_PLACES: usize = 20;
/// Marks listed by a name search, so that stations fit too.
const MAX_PLACE_MARKS: usize = 10;
const MAX_ROUTES: usize = 100;
const MAX_ROUTE_POINTS: usize = 500;
const MAX_MARKS: usize = 200;
const MAX_TRACKS: usize = 50;
const MAX_TRACK_POINTS: usize = 500;
const MAX_NAME_CHARS: usize = 100;
/// Rows read at a time.
const PAGE: usize = 500;
const ROUTES_SOURCE: &str = "Routes saved in Dhruva on this computer.";
const MARKS_SOURCE: &str = "Marks saved in Dhruva on this computer.";
const TRACKS_SOURCE: &str = "Tracks saved in Dhruva on this computer.";

/// Look for a place by name.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindPlaceArgs {
    /// Part of the name of a tide station or a saved mark, in any case.
    pub name: String,
    /// Give the places nearest to this point first.
    #[serde(default)]
    pub near: Option<Point>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutesArgs {
    /// Only routes whose name holds this text.
    #[serde(default)]
    pub name: Option<String>,
    /// The id of one route, to get its points.
    #[serde(default)]
    pub id: Option<String>,
}

/// Give a name, or all four edges of a box, or nothing for the newest marks.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarksArgs {
    /// Only marks whose name holds this text.
    #[serde(default)]
    pub name: Option<String>,
    /// South edge of a box, latitude in degrees.
    #[serde(default)]
    pub south_deg: Option<f64>,
    /// West edge of a box, longitude in degrees. Above the east edge when the box crosses 180 degrees.
    #[serde(default)]
    pub west_deg: Option<f64>,
    /// North edge of a box, latitude in degrees.
    #[serde(default)]
    pub north_deg: Option<f64>,
    /// East edge of a box, longitude in degrees.
    #[serde(default)]
    pub east_deg: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TracksArgs {
    /// The id of one track, to get its points.
    #[serde(default)]
    pub id: Option<String>,
    /// Only what is at or after this UTC time, like 2026-05-01T09:30:00Z.
    #[serde(default)]
    pub from_utc: Option<String>,
    /// Only what is at or before this UTC time, like 2026-05-01T17:00:00Z.
    #[serde(default)]
    pub to_utc: Option<String>,
}

#[derive(Serialize)]
struct Station {
    station_id: String,
    kind: &'static str,
    #[serde(flatten)]
    name: FromFiles,
    #[serde(flatten)]
    at: Pos,
    #[serde(skip_serializing_if = "Option::is_none")]
    distance_nm: Option<f64>,
}

#[derive(Serialize)]
struct Mark {
    id: Uuid,
    #[serde(flatten)]
    name: FromFiles,
    #[serde(flatten)]
    at: Pos,
    #[serde(skip_serializing_if = "Option::is_none")]
    distance_nm: Option<f64>,
}

fn mark(w: &Waypoint, near: Option<LatLon>) -> Mark {
    Mark {
        id: w.id,
        name: from_files(&w.name),
        at: pos(w.pos),
        distance_nm: near.map(|n| nm(distance_nm(n, w.pos))),
    }
}

#[derive(Serialize)]
struct Places {
    source: &'static str,
    tide_stations: Vec<Station>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    marks: Vec<Mark>,
    more_not_listed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
    #[serde(flatten)]
    gaps: TideGaps,
    note: &'static str,
}

fn name_arg(name: &str) -> Result<String, ToolError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(ToolError::BadInput(format!(
            "name must have 1 to {MAX_NAME_CHARS} characters."
        )));
    }
    Ok(name.to_string())
}

/// Whether `name` holds `part` (lower case already).
fn holds(name: &str, part: &str) -> bool {
    name.to_lowercase().contains(part)
}

pub fn find_place(ctx: &Ctx, args: FindPlaceArgs) -> Result<Answer, ToolError> {
    let wanted = name_arg(&args.name)?;
    let near = args.near.map(|p| p.check("near")).transpose()?;
    let lower = wanted.to_lowercase();

    let mut found: Vec<StationInfo> = ctx
        .reader
        .list_stations(WORLD, usize::MAX)?
        .into_iter()
        .filter(|s| holds(&s.name, &lower))
        .collect();
    match near {
        Some(n) => found.sort_by(|a, b| distance_nm(n, a.pos).total_cmp(&distance_nm(n, b.pos))),
        None => found.sort_by(|a, b| a.name.cmp(&b.name)),
    }

    // Saved is not looked at without the permission.
    let (mut marks, mut more_marks) = (Vec::new(), false);
    if ctx.allow.routes
        && let Some(saved) = ctx.saved.filter(|s| s.exists())
    {
        let mut list = saved.read(|s| marks_named(s, &lower))?;
        if let Some(n) = near {
            list.sort_by(|a, b| distance_nm(n, a.pos).total_cmp(&distance_nm(n, b.pos)));
        }
        more_marks = list.len() > MAX_PLACE_MARKS;
        marks = list
            .iter()
            .take(MAX_PLACE_MARKS)
            .map(|w| mark(w, near))
            .collect();
    }

    let room = MAX_PLACES - marks.len();
    let more = more_marks || found.len() > room;
    let tide_stations: Vec<Station> = found.iter().take(room).map(|s| station(s, near)).collect();
    let message = (tide_stations.is_empty() && marks.is_empty()).then_some(
        "Nothing found by that name. Names printed on charts can't be searched yet: \
         ask for a point.",
    );
    text(&Places {
        source: if ctx.allow.routes {
            "Dhruva's tide data and saved marks."
        } else {
            "Dhruva's tide data."
        },
        tide_stations,
        marks,
        more_not_listed: more,
        message,
        gaps: tide_gaps(ctx.reader),
        note: NAVIGATION,
    })
}

/// Every saved mark whose name holds `part` (lower case already), newest
/// first. Not the store's own search: that ignores case for ASCII only.
fn marks_named(s: &Store, part: &str) -> Result<Vec<Waypoint>, EngineError> {
    let mut list = all(|from, n| s.list_marks_page(from, n, None))?;
    list.retain(|w| holds(&w.name, part));
    Ok(list)
}

fn station(s: &StationInfo, near: Option<LatLon>) -> Station {
    Station {
        station_id: station_id(&s.id.0),
        kind: match s.kind {
            StationKind::Tide => "tide",
            StationKind::Current => "current",
        },
        name: from_files(&s.name),
        at: pos(s.pos),
        distance_nm: near.map(|n| nm(distance_nm(n, s.pos))),
    }
}

#[derive(Serialize)]
struct Nothing {
    source: &'static str,
    message: &'static str,
    note: &'static str,
}

/// The answer when there is no data file to read.
fn nothing(source: &'static str) -> Result<Answer, ToolError> {
    text(&Nothing {
        source,
        message: NOTHING_SAVED,
        note: NAVIGATION,
    })
}

#[derive(Serialize)]
struct RouteLine {
    id: Uuid,
    #[serde(flatten)]
    name: FromFiles,
    length_nm: f64,
    points: usize,
}

#[derive(Serialize)]
struct RouteList {
    source: &'static str,
    routes: Vec<RouteLine>,
    total: usize,
    note: &'static str,
}

#[derive(Serialize)]
struct RoutePoint {
    #[serde(flatten)]
    name: FromFiles,
    #[serde(flatten)]
    at: Pos,
}

#[derive(Serialize)]
struct OneRoute {
    source: &'static str,
    id: Uuid,
    #[serde(flatten)]
    name: FromFiles,
    length_nm: f64,
    points: usize,
    route_points: Vec<RoutePoint>,
    list_cut: bool,
    note: &'static str,
}

fn id_arg(id: &str) -> Result<Uuid, ToolError> {
    Uuid::parse_str(id).map_err(|_| ToolError::BadInput("id is not an id from a list.".into()))
}

/// Every row of a paged list.
pub(super) fn all<T>(
    mut page: impl FnMut(usize, usize) -> Result<(Vec<T>, usize), EngineError>,
) -> Result<Vec<T>, EngineError> {
    let mut out = Vec::new();
    loop {
        let (rows, total) = page(out.len(), PAGE)?;
        let done = rows.is_empty();
        out.extend(rows);
        if done || out.len() >= total {
            return Ok(out);
        }
    }
}

pub fn routes(ctx: &Ctx, args: RoutesArgs) -> Result<Answer, ToolError> {
    if !ctx.allow.routes {
        return Err(ToolError::NotAllowed(ROUTES_OFF));
    }
    if args.name.is_some() && args.id.is_some() {
        return Err(ToolError::BadInput(
            "Give a name or an id, not both.".into(),
        ));
    }
    let id = args.id.as_deref().map(id_arg).transpose()?;
    let part = args.name.as_deref().map(name_arg).transpose()?;
    let Some(saved) = ctx.saved.filter(|s| s.exists()) else {
        return nothing(ROUTES_SOURCE);
    };
    if let Some(id) = id {
        let route = saved.read(|s| s.get_route(id)).map_err(|e| match e {
            EngineError::NotFound => ToolError::BadInput("No saved route has that id.".into()),
            e => e.into(),
        })?;
        let length_nm = route
            .points
            .windows(2)
            .map(|w| distance_nm(w[0].pos, w[1].pos))
            .sum();
        return text(&OneRoute {
            source: ROUTES_SOURCE,
            id,
            name: from_files(&route.name),
            length_nm: nm(length_nm),
            points: route.points.len(),
            route_points: route
                .points
                .iter()
                .take(MAX_ROUTE_POINTS)
                .map(|w| RoutePoint {
                    name: from_files(&w.name),
                    at: pos(w.pos),
                })
                .collect(),
            list_cut: route.points.len() > MAX_ROUTE_POINTS,
            note: NAVIGATION,
        });
    }
    let (list, total) = saved.read(|s| match &part {
        None => s.list_routes_page(0, MAX_ROUTES),
        Some(part) => {
            let part = part.to_lowercase();
            let mut list = all(|from, n| s.list_routes_page(from, n))?;
            list.retain(|r| holds(&r.name, &part));
            let total = list.len();
            list.truncate(MAX_ROUTES);
            Ok((list, total))
        }
    })?;
    text(&RouteList {
        source: ROUTES_SOURCE,
        routes: list
            .into_iter()
            .map(|r| RouteLine {
                id: r.id,
                name: from_files(&r.name),
                length_nm: nm(r.length_nm),
                points: r.points,
            })
            .collect(),
        total,
        note: NAVIGATION,
    })
}

#[derive(Serialize)]
struct MarkList {
    source: &'static str,
    marks: Vec<Mark>,
    total: usize,
    note: &'static str,
}

/// The box of the four edges, if any was given.
fn box_arg(a: &MarksArgs) -> Result<Option<Bounds>, ToolError> {
    let edges = [a.south_deg, a.west_deg, a.north_deg, a.east_deg];
    if edges.iter().all(Option::is_none) {
        return Ok(None);
    }
    let [Some(south), Some(west), Some(north), Some(east)] = edges else {
        return Err(ToolError::BadInput(
            "A box needs south_deg, west_deg, north_deg and east_deg.".into(),
        ));
    };
    let corner = |lat_deg, lon_deg, name| Point { lat_deg, lon_deg }.check(name);
    corner(south, west, "south west corner")?;
    corner(north, east, "north east corner")?;
    if south > north {
        return Err(ToolError::BadInput("south_deg is above north_deg.".into()));
    }
    Ok(Some(Bounds {
        south,
        west,
        north,
        east,
    }))
}

pub fn marks(ctx: &Ctx, args: MarksArgs) -> Result<Answer, ToolError> {
    if !ctx.allow.routes {
        return Err(ToolError::NotAllowed(ROUTES_OFF));
    }
    let area = box_arg(&args)?;
    let part = args.name.as_deref().map(name_arg).transpose()?;
    if area.is_some() && part.is_some() {
        return Err(ToolError::BadInput(
            "Give a name or a box, not both.".into(),
        ));
    }
    let Some(saved) = ctx.saved.filter(|s| s.exists()) else {
        return nothing(MARKS_SOURCE);
    };
    let (list, total) = saved.read(|s: &Store| match (area, &part) {
        (Some(b), _) => s.marks_in_box(b.south, b.west, b.north, b.east, MAX_MARKS),
        (None, None) => s.list_marks_page(0, MAX_MARKS, None),
        (None, Some(part)) => {
            let mut list = marks_named(s, &part.to_lowercase())?;
            let total = list.len();
            list.truncate(MAX_MARKS);
            Ok((list, total))
        }
    })?;
    text(&MarkList {
        source: MARKS_SOURCE,
        marks: list.iter().map(|w| mark(w, None)).collect(),
        total,
        note: NAVIGATION,
    })
}

#[derive(Serialize)]
struct TrackLine {
    id: Uuid,
    #[serde(flatten)]
    name: FromFiles,
    started_utc: String,
    ended_utc: Option<String>,
    length_nm: f64,
    points: usize,
}

#[derive(Serialize)]
struct TrackList {
    source: &'static str,
    /// The newest last.
    tracks: Vec<TrackLine>,
    total: usize,
    note: &'static str,
}

#[derive(Serialize)]
struct TimedPoint {
    time_utc: Option<String>,
    #[serde(flatten)]
    at: Pos,
}

#[derive(Serialize)]
struct OneTrack {
    source: &'static str,
    id: Uuid,
    #[serde(flatten)]
    name: FromFiles,
    track_points: Vec<TimedPoint>,
    points_note: &'static str,
    note: &'static str,
}

pub fn tracks(ctx: &Ctx, args: TracksArgs) -> Result<Answer, ToolError> {
    if !ctx.allow.position {
        return Err(ToolError::NotAllowed(POSITION_OFF));
    }
    let id = args.id.as_deref().map(id_arg).transpose()?;
    let time = |t: &Option<String>, name| t.as_deref().map(|t| time_arg(t, name)).transpose();
    let from = time(&args.from_utc, "from_utc")?;
    let to = time(&args.to_utc, "to_utc")?;
    let Some(saved) = ctx.saved.filter(|s| s.exists()) else {
        return nothing(TRACKS_SOURCE);
    };
    if let Some(id) = id {
        let millis = |t: Option<chrono::DateTime<chrono::Utc>>| t.map(|t| t.timestamp_millis());
        let track = saved
            .read(|s| {
                // A point without a time counts as 0: in no time window.
                let from = millis(from).or(to.map(|_| 1));
                s.track_thinned(id, from, millis(to), MAX_TRACK_POINTS)
            })?
            .ok_or_else(|| ToolError::BadInput("No saved track has that id.".into()))?;
        return text(&OneTrack {
            source: TRACKS_SOURCE,
            id,
            name: from_files(&track.name),
            track_points: track
                .points
                .iter()
                .map(|&(ms, at)| TimedPoint {
                    // 0 is a point without a time.
                    time_utc: (ms != 0)
                        .then(|| chrono::DateTime::from_timestamp_millis(ms))
                        .flatten()
                        .map(utc),
                    at: pos(at),
                })
                .collect(),
            points_note: "At most 500 points, evenly spread. The track between them is left out.",
            note: NAVIGATION,
        });
    }
    let (list, total) = saved.read(|s| {
        if from.is_none() && to.is_none() {
            let total = s.list_tracks_page(0, 0, None)?.1;
            let first = total.saturating_sub(MAX_TRACKS);
            return Ok((s.list_tracks_page(first, MAX_TRACKS, None)?.0, total));
        }
        let mut list = all(|at, n| s.list_tracks_page(at, n, None))?;
        list.retain(|t| {
            from.is_none_or(|f| t.ended.unwrap_or(t.started) >= f)
                && to.is_none_or(|to| t.started <= to)
        });
        let total = list.len();
        list.drain(..total.saturating_sub(MAX_TRACKS));
        Ok((list, total))
    })?;
    text(&TrackList {
        source: TRACKS_SOURCE,
        tracks: list
            .into_iter()
            .map(|t| TrackLine {
                id: t.id,
                name: from_files(&t.name),
                started_utc: utc(t.started),
                ended_utc: t.ended.map(utc),
                length_nm: nm(t.length_nm),
                points: t.points,
            })
            .collect(),
        total,
        note: NAVIGATION,
    })
}
