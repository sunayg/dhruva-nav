// SPDX-License-Identifier: GPL-3.0-or-later

//! The Flutter-facing API. Mirrors `dhruva_engine::Engine` with plain data
//! types: times are milliseconds since the Unix epoch (UTC), ids are UUID
//! strings, paths are strings. Enums with data are flattened into a `kind`
//! plus optional fields so the Dart side needs no code generator of its own.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use dhruva_charts::{ChartInfo, ChartKind};
use dhruva_core::{ColourMode, LatLon};
use dhruva_engine::{
    AnchorConfig, AnchorState, Engine, EngineConfig, EngineError, EngineEvent, FixSource,
    FollowStatus, PositionFix, Route, RouteSummary, SimConfig, Track, TrackPoint, TrackSummary,
    Waypoint,
};
use flutter_rust_bridge::frb;
use uuid::Uuid;

use crate::frb_generated::StreamSink;

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

// Errors.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeErrorKind {
    Store,
    Chart,
    NotFound,
    NotBoatGps,
    InvalidInput,
    NoFix,
}

#[derive(Debug, Clone)]
pub struct BridgeError {
    pub kind: BridgeErrorKind,
    pub message: String,
}

impl From<EngineError> for BridgeError {
    fn from(e: EngineError) -> Self {
        let kind = match &e {
            EngineError::Store(_) => BridgeErrorKind::Store,
            EngineError::Chart(_) => BridgeErrorKind::Chart,
            EngineError::NotFound => BridgeErrorKind::NotFound,
            EngineError::NotBoatGps => BridgeErrorKind::NotBoatGps,
            EngineError::InvalidInput(_) => BridgeErrorKind::InvalidInput,
            EngineError::NoFix => BridgeErrorKind::NoFix,
        };
        BridgeError {
            kind,
            message: e.to_string(),
        }
    }
}

fn invalid(message: String) -> BridgeError {
    BridgeError {
        kind: BridgeErrorKind::InvalidInput,
        message,
    }
}

fn parse_id(s: &str) -> Result<Uuid, BridgeError> {
    Uuid::parse_str(s).map_err(|e| invalid(format!("bad id {s:?}: {e}")))
}

fn from_ms(ms: i64) -> Result<DateTime<Utc>, BridgeError> {
    DateTime::from_timestamp_millis(ms).ok_or_else(|| invalid(format!("bad time {ms}")))
}

// Plain data types.

#[derive(Debug, Clone, Copy)]
pub struct LatLonDto {
    pub lat: f64,
    pub lon: f64,
}

impl From<LatLon> for LatLonDto {
    fn from(p: LatLon) -> Self {
        LatLonDto {
            lat: p.lat,
            lon: p.lon,
        }
    }
}

impl From<LatLonDto> for LatLon {
    fn from(p: LatLonDto) -> Self {
        LatLon {
            lat: p.lat,
            lon: p.lon,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourModeDto {
    Day,
    Dusk,
    Night,
}

impl From<ColourModeDto> for ColourMode {
    fn from(m: ColourModeDto) -> Self {
        match m {
            ColourModeDto::Day => ColourMode::Day,
            ColourModeDto::Dusk => ColourMode::Dusk,
            ColourModeDto::Night => ColourMode::Night,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixSourceDto {
    Device,
    Simulator,
}

#[derive(Debug, Clone)]
pub struct PositionFixDto {
    pub pos: LatLonDto,
    pub sog_kn: Option<f64>,
    pub cog_deg: Option<f64>,
    pub accuracy_m: Option<f64>,
    pub time_ms: i64,
    pub source: FixSourceDto,
}

impl From<PositionFix> for PositionFixDto {
    fn from(f: PositionFix) -> Self {
        PositionFixDto {
            pos: f.pos.into(),
            sog_kn: f.sog_kn,
            cog_deg: f.cog_deg,
            accuracy_m: f.accuracy_m,
            time_ms: f.time.timestamp_millis(),
            source: match f.source {
                FixSource::Device => FixSourceDto::Device,
                FixSource::Simulator => FixSourceDto::Simulator,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SimConfigDto {
    pub start: LatLonDto,
    pub sog_kn: f64,
    pub cog_deg: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorStateKind {
    Disarmed,
    Watching,
    Dragging,
    GpsLost,
    PoorAccuracy,
}

/// Anchor watch state. Which fields are set depends on `kind`:
/// Watching: `distance_m`, `bearing_deg`; Dragging: `distance_m`;
/// GpsLost: `since_ms`; PoorAccuracy: `accuracy_m`.
#[derive(Debug, Clone)]
pub struct AnchorStateDto {
    pub kind: AnchorStateKind,
    /// True for Dragging, GpsLost and PoorAccuracy: sound the alarm.
    pub is_alarm: bool,
    pub distance_m: Option<f64>,
    pub bearing_deg: Option<f64>,
    pub since_ms: Option<i64>,
    pub accuracy_m: Option<f64>,
}

impl From<AnchorState> for AnchorStateDto {
    fn from(s: AnchorState) -> Self {
        let mut d = AnchorStateDto {
            kind: AnchorStateKind::Disarmed,
            is_alarm: s.is_alarm(),
            distance_m: None,
            bearing_deg: None,
            since_ms: None,
            accuracy_m: None,
        };
        match s {
            AnchorState::Disarmed => {}
            AnchorState::Watching {
                distance_m,
                bearing_deg,
            } => {
                d.kind = AnchorStateKind::Watching;
                d.distance_m = Some(distance_m);
                d.bearing_deg = Some(bearing_deg);
            }
            AnchorState::Dragging { distance_m } => {
                d.kind = AnchorStateKind::Dragging;
                d.distance_m = Some(distance_m);
            }
            AnchorState::GpsLost { since } => {
                d.kind = AnchorStateKind::GpsLost;
                d.since_ms = Some(since.timestamp_millis());
            }
            AnchorState::PoorAccuracy { accuracy_m } => {
                d.kind = AnchorStateKind::PoorAccuracy;
                d.accuracy_m = Some(accuracy_m);
            }
        }
        d
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AnchorConfigDto {
    pub anchor: LatLonDto,
    pub radius_m: f64,
}

impl From<AnchorConfig> for AnchorConfigDto {
    fn from(c: AnchorConfig) -> Self {
        AnchorConfigDto {
            anchor: c.anchor.into(),
            radius_m: c.radius_m,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FollowStatusDto {
    pub next_index: u32,
    pub next_name: String,
    pub dtw_nm: f64,
    pub btw_deg: f64,
    /// Positive when the boat is right of the leg.
    pub xte_nm: f64,
    pub eta_ms: Option<i64>,
    pub finished: bool,
}

impl From<FollowStatus> for FollowStatusDto {
    fn from(s: FollowStatus) -> Self {
        FollowStatusDto {
            next_index: u32::try_from(s.next_index).unwrap_or(u32::MAX),
            next_name: s.next_name,
            dtw_nm: s.dtw_nm,
            btw_deg: s.btw_deg,
            xte_nm: s.xte_nm,
            eta_ms: s.eta.map(|t| t.timestamp_millis()),
            finished: s.finished,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKindDto {
    Bsb,
    MbTiles,
    Basemap,
}

#[derive(Debug, Clone)]
pub struct ChartInfoDto {
    pub path: String,
    pub name: String,
    pub kind: ChartKindDto,
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
    /// Chart scale as 1:N; the base map uses the largest u32.
    pub scale: u32,
}

impl From<ChartInfo> for ChartInfoDto {
    fn from(c: ChartInfo) -> Self {
        ChartInfoDto {
            path: c.path.to_string_lossy().into_owned(),
            name: c.name,
            kind: match c.kind {
                ChartKind::Bsb => ChartKindDto::Bsb,
                ChartKind::MbTiles => ChartKindDto::MbTiles,
                ChartKind::Basemap => ChartKindDto::Basemap,
            },
            south: c.bounds.south,
            west: c.bounds.west,
            north: c.bounds.north,
            east: c.bounds.east,
            scale: c.scale,
        }
    }
}

/// A chart file or folder that could not be read.
#[derive(Debug, Clone)]
pub struct ChartErrorDto {
    pub path: String,
    pub message: String,
}

fn chart_errors(v: Vec<(PathBuf, String)>) -> Vec<ChartErrorDto> {
    v.into_iter()
        .map(|(p, message)| ChartErrorDto {
            path: p.to_string_lossy().into_owned(),
            message,
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct WaypointDto {
    pub id: String,
    pub name: String,
    pub pos: LatLonDto,
}

impl From<Waypoint> for WaypointDto {
    fn from(w: Waypoint) -> Self {
        WaypointDto {
            id: w.id.to_string(),
            name: w.name,
            pos: w.pos.into(),
        }
    }
}

impl TryFrom<WaypointDto> for Waypoint {
    type Error = BridgeError;
    fn try_from(w: WaypointDto) -> Result<Self, BridgeError> {
        Ok(Waypoint {
            id: parse_id(&w.id)?,
            name: w.name,
            pos: w.pos.into(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct RouteDto {
    pub id: String,
    pub name: String,
    pub points: Vec<WaypointDto>,
}

impl From<Route> for RouteDto {
    fn from(r: Route) -> Self {
        RouteDto {
            id: r.id.to_string(),
            name: r.name,
            points: r.points.into_iter().map(Into::into).collect(),
        }
    }
}

impl TryFrom<RouteDto> for Route {
    type Error = BridgeError;
    fn try_from(r: RouteDto) -> Result<Self, BridgeError> {
        Ok(Route {
            id: parse_id(&r.id)?,
            name: r.name,
            points: r
                .points
                .into_iter()
                .map(Waypoint::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct RouteSummaryDto {
    pub id: String,
    pub name: String,
    pub length_nm: f64,
    pub points: u32,
}

impl From<RouteSummary> for RouteSummaryDto {
    fn from(r: RouteSummary) -> Self {
        RouteSummaryDto {
            id: r.id.to_string(),
            name: r.name,
            length_nm: r.length_nm,
            points: u32::try_from(r.points).unwrap_or(u32::MAX),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackPointDto {
    pub pos: LatLonDto,
    pub time_ms: i64,
}

impl From<TrackPoint> for TrackPointDto {
    fn from(p: TrackPoint) -> Self {
        TrackPointDto {
            pos: p.pos.into(),
            time_ms: p.time.timestamp_millis(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackDto {
    pub id: String,
    pub name: String,
    pub points: Vec<TrackPointDto>,
}

impl From<Track> for TrackDto {
    fn from(t: Track) -> Self {
        TrackDto {
            id: t.id.to_string(),
            name: t.name,
            points: t.points.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrackSummaryDto {
    pub id: String,
    pub name: String,
    pub started_ms: i64,
    pub length_nm: f64,
}

impl From<TrackSummary> for TrackSummaryDto {
    fn from(t: TrackSummary) -> Self {
        TrackSummaryDto {
            id: t.id.to_string(),
            name: t.name,
            started_ms: t.started.timestamp_millis(),
            length_nm: t.length_nm,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineEventKind {
    Fix,
    Anchor,
    /// `follow` is `None` when no route is followed (or no usable fix yet).
    Follow,
    ChartsChanged,
}

/// One engine event. `fix` is set for Fix, `anchor` for Anchor, `follow`
/// (maybe) for Follow.
#[derive(Debug, Clone)]
pub struct EngineEventDto {
    pub kind: EngineEventKind,
    pub fix: Option<PositionFixDto>,
    pub anchor: Option<AnchorStateDto>,
    pub follow: Option<FollowStatusDto>,
}

impl From<EngineEvent> for EngineEventDto {
    fn from(e: EngineEvent) -> Self {
        let mut d = EngineEventDto {
            kind: EngineEventKind::ChartsChanged,
            fix: None,
            anchor: None,
            follow: None,
        };
        match e {
            EngineEvent::Fix(f) => {
                d.kind = EngineEventKind::Fix;
                d.fix = Some(f.into());
            }
            EngineEvent::Anchor(s) => {
                d.kind = EngineEventKind::Anchor;
                d.anchor = Some(s.into());
            }
            EngineEvent::Follow(s) => {
                d.kind = EngineEventKind::Follow;
                d.follow = s.map(Into::into);
            }
            EngineEvent::ChartsChanged => {}
        }
        d
    }
}

// The engine.

#[frb(opaque)]
pub struct DhruvaEngine {
    engine: Engine,
}

impl DhruvaEngine {
    /// Open the engine with its database in `data_dir`. `chart_dirs` is used
    /// until the user saves chart folders with `set_chart_dirs`.
    pub fn open(data_dir: String, chart_dirs: Vec<String>) -> Result<DhruvaEngine, BridgeError> {
        let cfg = EngineConfig::new(
            PathBuf::from(data_dir),
            chart_dirs.into_iter().map(PathBuf::from).collect(),
        );
        Ok(DhruvaEngine {
            engine: Engine::open(cfg)?,
        })
    }

    /// Forward every engine event to `sink` until the engine or the Dart
    /// stream goes away.
    #[frb(sync)]
    pub fn events(&self, sink: StreamSink<EngineEventDto>) {
        let rx = self.engine.subscribe();
        let _ = std::thread::Builder::new()
            .name("dhruva-events".into())
            .spawn(move || {
                while let Ok(ev) = rx.recv() {
                    if sink.add(ev.into()).is_err() {
                        return;
                    }
                }
            });
    }

    // Charts.

    pub fn render_tile(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourModeDto,
    ) -> Result<Vec<u8>, BridgeError> {
        Ok(self.engine.render_tile(z, x, y, mode.into())?)
    }

    #[frb(sync)]
    pub fn chart_dirs(&self) -> Vec<String> {
        self.engine
            .chart_dirs()
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    pub fn set_chart_dirs(&self, dirs: Vec<String>) -> Vec<ChartErrorDto> {
        chart_errors(
            self.engine
                .set_chart_dirs(dirs.into_iter().map(PathBuf::from).collect()),
        )
    }

    #[frb(sync)]
    pub fn charts(&self) -> Vec<ChartInfoDto> {
        self.engine.charts().into_iter().map(Into::into).collect()
    }

    #[frb(sync)]
    pub fn chart_errors(&self) -> Vec<ChartErrorDto> {
        chart_errors(self.engine.chart_errors())
    }

    // Position.

    /// A fix from the device GPS (the source is always Device). Accepted
    /// also while the simulator runs; it always reaches the anchor watch.
    #[frb(sync)]
    pub fn push_fix(&self, fix: PositionFixDto) -> Result<(), BridgeError> {
        self.engine.push_fix(PositionFix {
            pos: fix.pos.into(),
            sog_kn: fix.sog_kn,
            cog_deg: fix.cog_deg,
            accuracy_m: fix.accuracy_m,
            time: from_ms(fix.time_ms)?,
            source: FixSource::Device,
        });
        Ok(())
    }

    #[frb(sync)]
    pub fn set_simulator(&self, cfg: Option<SimConfigDto>) {
        self.engine.set_simulator(cfg.map(|c| SimConfig {
            start: c.start.into(),
            sog_kn: c.sog_kn,
            cog_deg: c.cog_deg,
        }));
    }

    #[frb(sync)]
    pub fn last_fix(&self) -> Option<PositionFixDto> {
        self.engine.last_fix().map(Into::into)
    }

    // Boat GPS.

    #[frb(sync)]
    pub fn boat_gps(&self) -> Option<bool> {
        self.engine.boat_gps()
    }

    #[frb(sync)]
    pub fn set_boat_gps(&self, v: bool) -> Result<(), BridgeError> {
        Ok(self.engine.set_boat_gps(v)?)
    }

    // Anchor watch.

    #[frb(sync)]
    pub fn arm_anchor(&self, at: Option<LatLonDto>, radius_m: f64) -> Result<(), BridgeError> {
        Ok(self.engine.arm_anchor(at.map(Into::into), radius_m)?)
    }

    #[frb(sync)]
    pub fn disarm_anchor(&self) -> Result<(), BridgeError> {
        Ok(self.engine.disarm_anchor()?)
    }

    #[frb(sync)]
    pub fn anchor_state(&self) -> AnchorStateDto {
        self.engine.anchor_state().into()
    }

    /// Why the anchor watch saved before the last shutdown could not be
    /// restored (the engine started disarmed). Show it to the user.
    #[frb(sync)]
    pub fn anchor_restore_error(&self) -> Option<String> {
        self.engine.anchor_restore_error()
    }

    #[frb(sync)]
    pub fn anchor_config(&self) -> Option<AnchorConfigDto> {
        self.engine.anchor_config().map(Into::into)
    }

    // Waypoints and routes.

    #[frb(sync)]
    pub fn save_waypoint(&self, w: WaypointDto) -> Result<(), BridgeError> {
        Ok(self.engine.save_waypoint(&w.try_into()?)?)
    }

    #[frb(sync)]
    pub fn list_waypoints(&self) -> Result<Vec<WaypointDto>, BridgeError> {
        Ok(self
            .engine
            .list_waypoints()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    #[frb(sync)]
    pub fn delete_waypoint(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.delete_waypoint(parse_id(&id)?)?)
    }

    #[frb(sync)]
    pub fn save_route(&self, r: RouteDto) -> Result<(), BridgeError> {
        Ok(self.engine.save_route(&r.try_into()?)?)
    }

    #[frb(sync)]
    pub fn get_route(&self, id: String) -> Result<RouteDto, BridgeError> {
        Ok(self.engine.get_route(parse_id(&id)?)?.into())
    }

    #[frb(sync)]
    pub fn list_routes(&self) -> Result<Vec<RouteSummaryDto>, BridgeError> {
        Ok(self
            .engine
            .list_routes()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    #[frb(sync)]
    pub fn delete_route(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.delete_route(parse_id(&id)?)?)
    }

    #[frb(sync)]
    pub fn activate_route(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.activate_route(parse_id(&id)?)?)
    }

    #[frb(sync)]
    pub fn deactivate_route(&self) {
        self.engine.deactivate_route();
    }

    #[frb(sync)]
    pub fn active_route_id(&self) -> Option<String> {
        self.engine.active_route_id().map(|id| id.to_string())
    }

    #[frb(sync)]
    pub fn follow_status(&self) -> Option<FollowStatusDto> {
        self.engine.follow_status().map(Into::into)
    }

    // Tracks.

    #[frb(sync)]
    pub fn start_track(&self, name: String) -> Result<String, BridgeError> {
        Ok(self.engine.start_track(&name)?.to_string())
    }

    #[frb(sync)]
    pub fn stop_track(&self) -> Result<(), BridgeError> {
        Ok(self.engine.stop_track()?)
    }

    #[frb(sync)]
    pub fn recording_track(&self) -> Option<String> {
        self.engine.recording_track().map(|id| id.to_string())
    }

    #[frb(sync)]
    pub fn get_track(&self, id: String) -> Result<TrackDto, BridgeError> {
        Ok(self.engine.get_track(parse_id(&id)?)?.into())
    }

    #[frb(sync)]
    pub fn list_tracks(&self) -> Result<Vec<TrackSummaryDto>, BridgeError> {
        Ok(self
            .engine
            .list_tracks()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    #[frb(sync)]
    pub fn delete_track(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.delete_track(parse_id(&id)?)?)
    }
}
