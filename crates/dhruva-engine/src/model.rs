// SPDX-License-Identifier: GPL-3.0-or-later

use chrono::{DateTime, Utc};
use dhruva_core::LatLon;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waypoint {
    pub id: Uuid,
    pub name: String,
    pub pos: LatLon,
    /// Chart symbol name (for example a MOB mark). `None` for a plain mark.
    pub sym: Option<String>,
    pub note: Option<String>,
    pub created: Option<DateTime<Utc>>,
    /// When the boat is expected at this point of a route (a route draft
    /// from a plugin). Marks never have one. Old stored data has
    /// none.
    #[serde(default)]
    pub eta: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub id: Uuid,
    pub name: String,
    pub points: Vec<Waypoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteSummary {
    pub id: Uuid,
    pub name: String,
    pub length_nm: f64,
    pub points: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackPoint {
    pub pos: LatLon,
    /// `None` for a point from a GPX file that has no time.
    pub time: Option<DateTime<Utc>>,
    /// Segment number inside the track (GPX `trkseg`). The recorder writes 0.
    pub segment: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Uuid,
    pub name: String,
    pub points: Vec<TrackPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackSummary {
    pub id: Uuid,
    pub name: String,
    pub started: DateTime<Utc>,
    /// Time of the track's last point that has a time; `None` if none has.
    pub ended: Option<DateTime<Utc>>,
    pub length_nm: f64,
    pub points: usize,
}

/// One element of a chart group as stored (JSON in `chart_groups.elements`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct StoredElement {
    pub path: PathBuf,
    #[serde(default)]
    pub excluded: Vec<PathBuf>,
}

/// The order of a page of marks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkOrder {
    /// The newest first.
    Newest,
    /// By name (ASCII letters in either case), ties by id.
    Name,
    /// The nearest to this place first, ties by name then id.
    Near(LatLon),
}

/// What the chart looks at: a box (`west > east` crosses 180°), the zoom,
/// and the size of a cluster cell on the screen. The cell size comes from
/// the app's theme, so the engine hard-codes no UI size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MarkView {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
    /// Web Mercator zoom of the chart (256 px tiles).
    pub zoom: f64,
    pub cell_px: f64,
}

/// One thing the chart draws for the marks in view.
#[derive(Debug, Clone, PartialEq)]
pub enum MarkItem {
    Mark(Waypoint),
    /// Two or more marks that share a screen cell. `west..east` may pass
    /// 180 (then `east` is above 180).
    Cluster {
        center: LatLon,
        count: usize,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
    },
}

/// The marks in view: every mark up to [`MAX_EXACT_MARKS`], clusters above
/// it, and how many marks the view holds in all.
#[derive(Debug, Clone, PartialEq)]
pub struct MarksInView {
    pub items: Vec<MarkItem>,
    pub total: usize,
}

/// Most marks in view that are sent one by one; above it they cluster.
pub const MAX_EXACT_MARKS: usize = 300;
