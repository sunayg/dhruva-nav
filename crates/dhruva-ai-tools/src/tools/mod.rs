// SPDX-License-Identifier: GPL-3.0-or-later

//! The reading and checking tools. Each takes a [`Ctx`] and its arguments
//! and answers with JSON text. None changes anything.
//!
//! The caller runs [`Reader::ready`] before a tool that needs charts or
//! tides. A tool that still finds them not ready says so: never "nothing
//! here".

mod charts;
mod image;
mod route;
mod saved;
mod tides;

use chrono::{DateTime, SecondsFormat, Utc};
use dhruva_core::{LatLon, M_PER_NM};
use dhruva_engine::EngineError;
use dhruva_plugin_protocol::HostError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::gate::Allow;
use crate::reader::Reader;
use crate::saved::Saved;

pub use charts::{ChartAtArgs, chart_at};
pub use image::{ChartImageArgs, ImageMode, chart_image};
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

/// What a tool may work with.
pub struct Ctx<'a> {
    pub reader: &'a Reader,
    pub saved: Option<&'a Saved>,
    pub allow: Allow,
    pub now: DateTime<Utc>,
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
}

impl From<EngineError> for ToolError {
    fn from(e: EngineError) -> ToolError {
        match e {
            // No engine yet, or Dhruva's data file needs Dhruva.
            EngineError::DataUnavailable(text) => ToolError::NotReady(text),
            EngineError::InvalidInput(text) => ToolError::BadInput(text),
            e => ToolError::Failed(e.to_string()),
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
            HostError::Failed(text) => ToolError::Failed(text),
            e => ToolError::Failed(format!("the chart check failed: {e:?}")),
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
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT_CHARS)
        .collect()
}

fn from_files(text: &str) -> FromFiles {
    FromFiles {
        text_from_files: clean(text),
    }
}

/// What the charts could not read, named in every answer about them.
#[derive(Debug, Serialize)]
struct Gaps {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    missing_chart_folders: Vec<FromFiles>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    skipped_charts: Vec<FromFiles>,
}

fn gaps(reader: &Reader) -> Gaps {
    Gaps {
        // The folder's own name: its full path says more than is needed.
        missing_chart_folders: reader
            .missing_folders()
            .iter()
            .map(|p| from_files(&p.file_name().unwrap_or(p.as_os_str()).to_string_lossy()))
            .collect(),
        skipped_charts: reader
            .chart_errors()
            .iter()
            .map(|e| from_files(e))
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

/// Depths and heights, in metres.
fn metres(v: f64) -> f64 {
    round(v, 1)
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

/// Metres in `nm` nautical miles.
fn nm_to_m(nm: f64) -> f64 {
    nm * M_PER_NM
}

#[cfg(test)]
mod tests {
    use super::*;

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
