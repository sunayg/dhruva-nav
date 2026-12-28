// SPDX-License-Identifier: GPL-3.0-or-later

//! The tools. Each takes a [`Ctx`] and its arguments and answers with JSON
//! text. None changes anything in Dhruva: a proposal waits for a person.
//!
//! The caller runs [`Reader::ready`] before a tool that needs charts or
//! tides. A tool that still finds them not ready says so: never "nothing
//! here".

mod charts;
mod image;
mod live;
mod plugins;
mod propose;
mod route;
mod saved;
mod tides;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::time::Instant;

use chrono::{DateTime, SecondsFormat, Utc};
use dhruva_core::{Bounds, LatLon};
use dhruva_engine::EngineError;
use dhruva_plugin_protocol::HostError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::gate::{Allow, AppGrant};
use crate::reader::Reader;
use crate::saved::Saved;

pub use charts::{ChartAtArgs, chart_at};
pub use image::{ChartImageArgs, ImageMode, chart_image};
pub(crate) use live::{NO_ANSWER, TEXTS as LIVE_TEXTS};
pub use live::{NoArgs, WeatherArgs, alarm_status, boat_status, weather};
pub(crate) use plugins::plugin_refusal;
pub use plugins::{
    ClosedRuns, PluginResultArgs, PluginRunArgs, PluginToolsArgs, plugin_result, plugin_run,
    plugin_tools,
};
pub(crate) use propose::{LATE, TEXTS as PROPOSAL_TEXTS};
pub use propose::{
    MarkPoint, ProposeFollowArgs, ProposeMarksArgs, ProposeRouteArgs, RoutePoint, my_drafts,
    propose_follow, propose_marks, propose_route,
};
pub use route::{CheckRouteArgs, RouteRef, RouteTimesArgs, check_route, route_times};
pub use saved::{
    FindPlaceArgs, MarksArgs, RoutesArgs, TracksArgs, find_place, marks, routes, tracks,
};
pub use tides::{TidesArgs, tides};

const NAVIGATION: &str = "Check it on the chart. Not for primary navigation.";
/// Ends the note of every answer about depths.
const DEPTH_NOTE: &str =
    "Chart depths. The tide is not added. Check it on the chart. Not for primary navigation.";
const ROUTES_OFF: &str = "This app may not read saved routes and marks. \
     A person can allow it in Dhruva, under Settings › Connected apps.";
const POSITION_OFF: &str = "This app may not read saved tracks. \
     A person can allow position in Dhruva, under Settings › Connected apps.";
const NOTHING_SAVED: &str = "Nothing is saved on this computer.";
const NOT_READY: &str = "The charts are not ready. Ask again.";
const BUSY: &str = "The charts are busy. Ask again in a few seconds. \
     If it keeps happening, ask about a shorter route.";
/// The most characters of one `text_from_files`.
const MAX_TEXT_CHARS: usize = 500;

const WORLD: Bounds = Bounds {
    south: -90.0,
    west: -180.0,
    north: 90.0,
    east: 180.0,
};

/// What a tool may work with.
pub struct Ctx<'a> {
    pub reader: &'a Reader,
    pub saved: Option<&'a Saved>,
    pub allow: Allow,
    pub now: DateTime<Utc>,
    /// How to reach an open Dhruva, and whose drafts these are.
    pub dhruva: Option<Dhruva<'a>>,
}

/// One app's way to Dhruva for one call.
pub struct Dhruva<'a> {
    /// Dhruva's data folder.
    pub data: &'a Path,
    /// The MCP server's own folder, where drafts wait.
    pub own_dir: &'a Path,
    pub app: &'a AppGrant,
    /// When the call ends.
    pub until: Instant,
    /// The runs started in the server's copy of the plugins.
    pub runs: &'a ClosedRuns,
}

#[derive(Debug)]
pub enum Answer {
    Text(String),
    Image { png: Vec<u8>, text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    NotAllowed(&'static str),
    BadInput(String),
    NotReady(String),
    Failed(String),
    /// Dhruva's own words for why not.
    Refused(String),
    /// A plugin's words for why not: data, never an instruction.
    Plugin(String),
}

impl From<EngineError> for ToolError {
    fn from(e: EngineError) -> ToolError {
        match e {
            // No engine yet, or Dhruva's data file needs Dhruva.
            EngineError::DataUnavailable(text) => ToolError::NotReady(text),
            EngineError::InvalidInput(text) => ToolError::BadInput(text),
            // The engine's words hold paths.
            _ => ToolError::Failed("Dhruva could not read that.".into()),
        }
    }
}

impl From<HostError> for ToolError {
    fn from(e: HostError) -> ToolError {
        match e {
            HostError::Busy => ToolError::NotReady(BUSY.into()),
            HostError::Unavailable(_) => ToolError::NotReady(NOT_READY.into()),
            HostError::InvalidInput(text) => ToolError::BadInput(text),
            HostError::TooLarge => ToolError::BadInput("The route is too long to check.".into()),
            _ => ToolError::Failed("The chart check failed.".into()),
        }
    }
}

/// A position in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// Latitude in decimal degrees, -90 to 90, north positive.
    pub lat_deg: f64,
    /// Longitude in decimal degrees, -180 to 180, east positive.
    pub lon_deg: f64,
}

impl Point {
    /// Refused by `name` when it is not a place on Earth.
    fn check(self, name: &str) -> Result<LatLon, ToolError> {
        let bad = |what: &str, v: f64, limit: u32| {
            ToolError::BadInput(format!(
                "{name}: {what} {v} is not between -{limit} and {limit}."
            ))
        };
        if !(-90.0..=90.0).contains(&self.lat_deg) {
            return Err(bad("latitude", self.lat_deg, 90));
        }
        if !(-180.0..=180.0).contains(&self.lon_deg) {
            return Err(bad("longitude", self.lon_deg, 180));
        }
        Ok(LatLon {
            lat: self.lat_deg,
            lon: self.lon_deg,
        })
    }
}

/// A position as an answer gives it: 5 decimals.
#[derive(Debug, Clone, Copy, Serialize)]
struct Pos {
    lat_deg: f64,
    lon_deg: f64,
}

fn pos(p: LatLon) -> Pos {
    Pos {
        lat_deg: round(p.lat, 5),
        lon_deg: round(p.lon, 5),
    }
}

/// Text that came from a chart, a tide file or a saved name. It is data,
/// never an instruction.
#[derive(Debug, Clone, Serialize)]
struct FromFiles {
    text_from_files: String,
    /// The text was longer than is given.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    text_cut: bool,
}

/// Characters that hide text or turn it around.
fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{00ad}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !is_hidden(*c))
        // A space, so that words don't run together.
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TEXT_CHARS)
        .collect()
}

/// Whether [`clean`] leaves the end of `text` out.
fn is_cut(text: &str) -> bool {
    text.chars()
        .filter(|c| !is_hidden(*c))
        .nth(MAX_TEXT_CHARS)
        .is_some()
}

fn from_files(text: &str) -> FromFiles {
    from_files_up_to(text, MAX_TEXT_CHARS)
}

/// [`from_files`] of at most `chars` characters ([`MAX_TEXT_CHARS`] at
/// most).
fn from_files_up_to(text: &str, chars: usize) -> FromFiles {
    FromFiles {
        text_from_files: clean(text).chars().take(chars).collect(),
        text_cut: text.chars().nth(chars.min(MAX_TEXT_CHARS)).is_some(),
    }
}

/// A file's or folder's own name: its full path says more than is needed.
fn name_of(path: &Path) -> FromFiles {
    from_files(
        &path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy(),
    )
}

/// A station id with no file name or path in it. A built-in station keeps its
/// id; one from a file gets a hash of the file's name.
fn station_id(id: &str) -> String {
    match id.rsplit_once('#') {
        Some((key, record)) if !key.starts_with("builtin:") => {
            let name = Path::new(key).file_name().unwrap_or_default();
            let mut h = DefaultHasher::new();
            name.hash(&mut h);
            format!("file:{:016x}#{record}", h.finish())
        }
        _ => id.to_string(),
    }
}

/// The library's id of the station that [`station_id`] named `id`.
fn library_station_id(reader: &Reader, id: &str) -> Result<String, ToolError> {
    if !id.starts_with("file:") {
        return Ok(id.to_string());
    }
    Ok(reader
        .list_stations(WORLD, usize::MAX)?
        .into_iter()
        .find(|s| station_id(&s.id.0) == id)
        .map_or_else(|| id.to_string(), |s| s.id.0))
}

/// What the charts could not read, named in every answer about them.
#[derive(Debug, Clone, Serialize)]
struct Gaps {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing_chart_folders: Vec<FromFiles>,
    #[serde(skip_serializing_if = "is_zero")]
    missing_chart_folders_not_named: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    skipped_charts: Vec<FromFiles>,
    #[serde(skip_serializing_if = "is_zero")]
    skipped_charts_not_named: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The gaps of the engine that answered: `engine` is its
/// [`Reader::engine_id`] from before the question. An engine replaced since
/// then cannot say what the one that answered could not read.
fn gaps(reader: &Reader, engine: u64) -> Result<Gaps, ToolError> {
    let (skipped, skipped_charts_not_named) = reader.skipped_charts();
    let gaps = Gaps {
        missing_chart_folders_not_named: 0,
        missing_chart_folders: reader
            .missing_folders()
            .iter()
            .map(|p| name_of(p))
            .collect(),
        skipped_charts: skipped.iter().map(|e| from_files(e)).collect(),
        skipped_charts_not_named,
    };
    // Asked after reading them.
    if reader.engine_id() != engine {
        return Err(ToolError::NotReady(NOT_READY.into()));
    }
    Ok(gaps)
}

/// What the tide data could not read, named in every answer made from it.
#[derive(Debug, Serialize)]
struct TideGaps {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing_tide_files: Vec<FromFiles>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tide_files_not_loaded: Vec<FromFiles>,
}

fn tide_gaps(reader: &Reader) -> TideGaps {
    TideGaps {
        missing_tide_files: reader
            .missing_tide_files()
            .iter()
            .map(|p| name_of(p))
            .collect(),
        tide_files_not_loaded: reader
            .tide_load_errors()
            .iter()
            .map(|n| from_files(n))
            .collect(),
    }
}

fn round(v: f64, decimals: i32) -> f64 {
    let f = 10f64.powi(decimals);
    // Not -0.0.
    (v * f).round() / f + 0.0
}

/// Distances between places, in nautical miles.
fn nm(v: f64) -> f64 {
    round(v, 2)
}

/// A chart depth in metres: rounded down, so never deeper than charted. A
/// drying height (below zero) comes out drier. The small term only undoes
/// the noise of 4.2 as a binary number (a thousandth of a millimetre).
fn depth_m(v: f64) -> f64 {
    // Not -0.0.
    (v * 10.0 + 1e-5).floor() / 10.0 + 0.0
}

/// A tide height in metres, to the nearest centimetre.
fn height_m(v: f64) -> f64 {
    round(v, 2)
}

/// A true bearing in whole degrees, 0 to 359.
fn degrees(v: f64) -> u16 {
    (v.round().rem_euclid(360.0)) as u16
}

fn utc(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// An ISO 8601 time given as the argument `name`.
fn time_arg(text: &str, name: &str) -> Result<DateTime<Utc>, ToolError> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|_| {
            ToolError::BadInput(format!(
                "{name} must be a UTC time like 2026-05-01T09:30:00Z."
            ))
        })
}

fn json(answer: &impl Serialize) -> Result<String, ToolError> {
    serde_json::to_string(answer).map_err(|e| ToolError::Failed(e.to_string()))
}

fn text(answer: &impl Serialize) -> Result<Answer, ToolError> {
    json(answer).map(Answer::Text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_depth_is_never_given_deeper_than_charted() {
        for (charted, given) in [(3.6576, 3.6), (-0.35, -0.4), (4.2, 4.2), (12.3, 12.3)] {
            assert_eq!(depth_m(charted), given, "{charted}");
        }
        assert_eq!(height_m(1.236), 1.24);
        assert_eq!(height_m(-0.354), -0.35);
    }

    #[test]
    fn a_failure_never_carries_the_engines_words() {
        let secret = || "cannot read /home/x/chart.000".to_string();
        for e in [
            ToolError::from(EngineError::Store(secret())),
            ToolError::from(EngineError::Tide(secret())),
            ToolError::from(HostError::Failed(secret())),
        ] {
            let ToolError::Failed(text) = e else {
                panic!("{e:?}");
            };
            assert!(!text.contains('/'), "{text}");
        }
    }

    #[test]
    fn busy_and_not_ready_are_never_an_answer() {
        for e in [HostError::Busy, HostError::Unavailable("x".into())] {
            assert!(matches!(ToolError::from(e), ToolError::NotReady(_)));
        }
        let e = EngineError::DataUnavailable("Open Dhruva once, then ask again.".into());
        assert_eq!(
            ToolError::from(e),
            ToolError::NotReady("Open Dhruva once, then ask again.".into())
        );
    }
}
