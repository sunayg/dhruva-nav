// SPDX-License-Identifier: GPL-3.0-or-later
use chrono::{DateTime, Utc};
use dhruva_core::LatLon;

/// Size and count limits. A file over any limit fails at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    pub file_bytes: u64,
    pub track_points: usize,
    pub marks: usize,
    pub routes: usize,
    pub route_points: usize,
    /// Longest text field kept. Longer text is cut, with a problem.
    pub text_bytes: usize,
    /// Most text one route keeps in its point names and ids. Past it, names
    /// are dropped (the points are kept), with one problem line.
    pub route_text_bytes: usize,
    pub depth: usize,
}

/// Most track points one file may hold. Dhruva reads no more, so an export
/// above it could not be read back.
pub const TRACK_POINT_LIMIT: usize = 2_000_000;

impl Default for Limits {
    fn default() -> Self {
        Limits {
            file_bytes: 1 << 30,
            track_points: TRACK_POINT_LIMIT,
            marks: 100_000,
            routes: 10_000,
            route_points: 10_000,
            text_bytes: 4096,
            route_text_bytes: 4 << 20,
            depth: 64,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpxPoint {
    pub pos: LatLon,
    pub name: Option<String>,
    pub time: Option<DateTime<Utc>>,
    pub sym: Option<String>,
    pub desc: Option<String>,
    pub cmt: Option<String>,
    pub guid: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpxRoute {
    pub name: Option<String>,
    pub guid: Option<String>,
    pub points: Vec<GpxPoint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpxTrackHead {
    pub name: Option<String>,
    pub guid: Option<String>,
}

/// Something the reader skipped or changed, in plain English.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub text: String,
    /// How many items or points were dropped for this problem: 1 for a
    /// point that is left out, 0 for a note about text that was cut or a
    /// time that was dropped from a point that is kept. A closing line
    /// about unlisted problems carries the dropped ones among them.
    pub skipped: usize,
}

/// The sink asks the reader to stop (for example a write failed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinkStop(pub String);

/// Receives items as they are read. `index` counts from 0 in file order,
/// separately for marks, routes and tracks. Problem texts count from 1.
pub trait GpxSink {
    fn waypoint(&mut self, index: usize, p: GpxPoint) -> Result<(), SinkStop>;
    fn route(&mut self, index: usize, r: GpxRoute) -> Result<(), SinkStop>;
    fn track_start(&mut self, index: usize, t: GpxTrackHead) -> Result<(), SinkStop>;
    fn track_point(
        &mut self,
        segment: u32,
        pos: LatLon,
        time: Option<DateTime<Utc>>,
    ) -> Result<(), SinkStop>;
    fn track_end(&mut self) -> Result<(), SinkStop>;
    fn problem(&mut self, p: Problem);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadSummary {
    /// Set when the file ends early, e.g. "file ends early after track 2".
    pub truncated: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GpxFileError {
    #[error("not an XML file: {0}")]
    NotXml(String),
    #[error("not a GPX file: the first element is not <gpx>")]
    NotGpx,
    #[error("GPX files never need a DTD")]
    Doctype,
    #[error("file too large: {0}")]
    TooLarge(String),
    #[error("the file is damaged: {0}")]
    Malformed(String),
    #[error("UTF-16 files are not supported; save the file as UTF-8")]
    Utf16,
    #[error("cannot read the file: {0}")]
    Io(String),
    #[error("import stopped: {0}")]
    Stopped(String),
}

pub type TrackPoints = Vec<(u32, LatLon, Option<DateTime<Utc>>)>;

/// A sink that keeps everything in memory. For tests and small files.
#[derive(Debug, Default)]
pub struct Collect {
    pub waypoints: Vec<GpxPoint>,
    pub routes: Vec<GpxRoute>,
    pub tracks: Vec<(GpxTrackHead, TrackPoints)>,
    pub problems: Vec<Problem>,
}

impl GpxSink for Collect {
    fn waypoint(&mut self, _index: usize, p: GpxPoint) -> Result<(), SinkStop> {
        self.waypoints.push(p);
        Ok(())
    }
    fn route(&mut self, _index: usize, r: GpxRoute) -> Result<(), SinkStop> {
        self.routes.push(r);
        Ok(())
    }
    fn track_start(&mut self, _index: usize, t: GpxTrackHead) -> Result<(), SinkStop> {
        self.tracks.push((t, Vec::new()));
        Ok(())
    }
    fn track_point(
        &mut self,
        segment: u32,
        pos: LatLon,
        time: Option<DateTime<Utc>>,
    ) -> Result<(), SinkStop> {
        if let Some((_, pts)) = self.tracks.last_mut() {
            pts.push((segment, pos, time));
        }
        Ok(())
    }
    fn track_end(&mut self) -> Result<(), SinkStop> {
        Ok(())
    }
    fn problem(&mut self, p: Problem) {
        self.problems.push(p);
    }
}
