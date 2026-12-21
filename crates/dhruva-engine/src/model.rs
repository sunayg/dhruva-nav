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
