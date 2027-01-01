// SPDX-License-Identifier: GPL-3.0-or-later

//! The Flutter-facing API. Mirrors `dhruva_engine::Engine` with plain data
//! types: times are milliseconds since the Unix epoch (UTC), ids are UUID
//! strings, paths are strings. Enums with data are flattened into a `kind`
//! plus optional fields so the Dart side needs no code generator of its own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use dhruva_charts::{ChartGroup, ChartInfo, ChartKind, GroupElement};
use dhruva_core::{ColourMode, LatLon, MagZone, bearing_deg, distance_nm};
use dhruva_download::sources::{Format, Pack, Source, SourceList};
use dhruva_engine::downloads::PackUpdate;
use dhruva_engine::import::{ImportError, ImportPlan, SourceEntry, margin_bytes};
use dhruva_engine::import_job::{self, JobEnd};
use dhruva_engine::places::{self, Place};
use dhruva_engine::{
    AnchorConfig, AnchorState, CellSummary, ChartCard, ChartHere, ChartHereState, ChartNotice,
    ChartObject, ChartProblem, Cm93AreaInfo, ColoursAsk, ColoursNow, DataStoreCause,
    DataStoreError, DoneCounts, DownloadJob, Engine, EngineConfig, EngineError, EngineEvent,
    FixSource, FollowStatus, GroupNotice, HandColour, ImportState, InstalledPack, JobPhase,
    MarkItem, MarkOrder, MarkView, MobCause, MobClearReport, MobClearTrack, MobMark, MobState,
    ModelInfo, ModelSource, NO_ACCESS_PREFIX, ObjectAttribute, ObjectsAt, PackCheck, PauseWhy,
    PlaceFrom, PositionFix, Prim, Route, RouteSummary, SimConfig, SunEvent, Track, TrackPoint,
    TrackSummary, Variation, VariationSource, ViewArea, ViewCoverage, Waypoint, chart_problem,
};
use dhruva_plugin_protocol as proto;
use dhruva_s52::{DisplayCategory, S52Settings};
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
    /// A whole file is unusable (for example a bad `WMM.COF`); the message
    /// names it.
    BadFile,
    /// The user cancelled an import. Not a failure to show.
    ImportCancelled,
    /// Another import, or a library change, is running.
    ImportBusy,
    /// The copy does not fit in the free space.
    ImportNoRoom,
    /// One file of an import could not be read or written, or a name from
    /// the picker is refused; the message names it.
    ImportBadFile,
    /// An import step outside any one file failed (the Charts folder).
    ImportFailed,
    /// A chart download could not reach the internet.
    NoInternet,
    /// A chart server stopped answering (a time limit ran out); the
    /// internet may be fine.
    NoAnswer,
    /// A chart server answered with an error; the message says which.
    ServerError,
    /// A chart download does not fit in the free space.
    NoRoom,
    /// A downloaded archive is unsafe or cannot be unpacked; the message
    /// names the file.
    BadArchive,
    /// An update was asked for on mobile data. Updates wait for Wi-Fi.
    MeteredUpdate,
    /// The download would replace the charts in a folder another download
    /// made (the other form of the region) and the user has not said yes
    /// to "Replace?". The message is the folder name; ask, then call again
    /// with `replace` true.
    ReplaceNeeded,
    /// A download cannot do this now (the pack is already in Downloads,
    /// or it is being moved into place); the message says why.
    Busy,
    /// A chart server was not reached; the message is the technical reason.
    Unreachable,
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
            EngineError::BadFile(_) => BridgeErrorKind::BadFile,
            EngineError::NoFix => BridgeErrorKind::NoFix,
            // A tide error is shown to the user as the engine wrote it.
            EngineError::Tide(_) => BridgeErrorKind::InvalidInput,
            // Shown as the engine wrote it.
            EngineError::DataUnavailable(_) => BridgeErrorKind::Store,
            EngineError::Import(i) => match i {
                ImportError::Cancelled => BridgeErrorKind::ImportCancelled,
                ImportError::NoRoom { .. } => BridgeErrorKind::ImportNoRoom,
                ImportError::Io { .. } | ImportError::BadName(_) => BridgeErrorKind::ImportBadFile,
                ImportError::Folder { .. }
                | ImportError::BadIndex(_)
                | ImportError::OtherSource(_) => BridgeErrorKind::ImportFailed,
            },
            EngineError::ImportBusy => BridgeErrorKind::ImportBusy,
            EngineError::NoInternet => BridgeErrorKind::NoInternet,
            EngineError::NoAnswer => BridgeErrorKind::NoAnswer,
            EngineError::Unreachable(_) => BridgeErrorKind::Unreachable,
            EngineError::Server(_) => BridgeErrorKind::ServerError,
            EngineError::NoRoom { .. } => BridgeErrorKind::NoRoom,
            EngineError::BadArchive(_) => BridgeErrorKind::BadArchive,
            EngineError::Busy(_) => BridgeErrorKind::Busy,
            EngineError::MeteredUpdate => BridgeErrorKind::MeteredUpdate,
            EngineError::ReplaceNeeded(_) => BridgeErrorKind::ReplaceNeeded,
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

#[derive(Debug, Clone, Copy, PartialEq)]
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

impl From<ColourMode> for ColourModeDto {
    fn from(m: ColourMode) -> Self {
        match m {
            ColourMode::Day => ColourModeDto::Day,
            ColourMode::Dusk => ColourModeDto::Dusk,
            ColourMode::Night => ColourModeDto::Night,
        }
    }
}

// Auto colours. See `Engine::colours`.

/// A colour picked by hand, and when it gives way to Auto again (`None`
/// until there is a place to work that out from).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandColourDto {
    pub mode: ColourModeDto,
    pub ends_ms: Option<i64>,
}

impl From<HandColourDto> for HandColour {
    fn from(h: HandColourDto) -> Self {
        HandColour {
            mode: h.mode.into(),
            // A saved time that is no time has passed.
            ends: h
                .ends_ms
                .map(|ms| from_ms(ms).unwrap_or(DateTime::<Utc>::MIN_UTC)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SunEventDto {
    FirstLight,
    Sunrise,
    Sunset,
    Dark,
}

/// Where the sun was worked out for: the boat now, the last known place, or
/// nowhere yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourPlaceDto {
    Current,
    Last,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColoursAskDto {
    /// Auto colours is on.
    pub auto: bool,
    pub hand: Option<HandColourDto>,
    /// The colours on screen now.
    pub shown: ColourModeDto,
    /// The `save_place` of an earlier answer.
    pub saved_place: Option<LatLonDto>,
    /// An anchor alarm or MOB alarm screen is up.
    pub alarm_up: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColoursNowDto {
    /// The colours to show.
    pub mode: ColourModeDto,
    /// The hand choice to keep; `None` when there is none any more.
    pub hand: Option<HandColourDto>,
    /// When the colours next change or the hand choice ends.
    pub next_ms: Option<i64>,
    /// What happens then; `None` also for the 24 hour end.
    pub next: Option<SunEventDto>,
    pub place: ColourPlaceDto,
    /// A brighter change waits for the alarm screen to close.
    pub waiting: bool,
    /// The place to keep, when there is a new one (else keep the old).
    pub save_place: Option<LatLonDto>,
    /// Ask again after this long (1 s to 60 s).
    pub check_in_ms: u32,
}

impl From<ColoursAskDto> for ColoursAsk {
    fn from(a: ColoursAskDto) -> Self {
        ColoursAsk {
            auto: a.auto,
            hand: a.hand.map(Into::into),
            shown: a.shown.into(),
            saved_place: a.saved_place.map(Into::into),
            alarm_up: a.alarm_up,
        }
    }
}

impl From<ColoursNow> for ColoursNowDto {
    fn from(n: ColoursNow) -> Self {
        ColoursNowDto {
            mode: n.mode.into(),
            hand: n.hand.map(|h| HandColourDto {
                mode: h.mode.into(),
                ends_ms: h.ends.map(|t| t.timestamp_millis()),
            }),
            next_ms: n.next_at.map(|t| t.timestamp_millis()),
            next: n.next_event.map(|e| match e {
                SunEvent::FirstLight => SunEventDto::FirstLight,
                SunEvent::Sunrise => SunEventDto::Sunrise,
                SunEvent::Sunset => SunEventDto::Sunset,
                SunEvent::Dark => SunEventDto::Dark,
            }),
            place: match n.place {
                PlaceFrom::Current => ColourPlaceDto::Current,
                PlaceFrom::Last => ColourPlaceDto::Last,
                PlaceFrom::None => ColourPlaceDto::None,
            },
            waiting: n.waiting,
            save_place: n.save_place.map(Into::into),
            check_in_ms: u32::try_from(n.check_in.num_milliseconds()).unwrap_or(1_000),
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

/// Distance in nautical miles and initial true bearing (0 to 360 degrees)
/// between two places.
#[derive(Debug, Clone, Copy)]
pub struct RangeBearingDto {
    pub distance_nm: f64,
    pub bearing_deg: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct SimConfigDto {
    pub start: LatLonDto,
    pub sog_kn: f64,
    pub cog_deg: f64,
}

impl TryFrom<SimConfigDto> for SimConfig {
    type Error = BridgeError;
    /// Rejects a speed that is not a finite number of at least 0, a course
    /// outside 0 to 360 degrees, and a start off the globe.
    fn try_from(c: SimConfigDto) -> Result<Self, BridgeError> {
        if !(c.sog_kn.is_finite() && c.sog_kn >= 0.0) {
            return Err(invalid(format!(
                "simulator speed must be 0 kn or more, got {}",
                c.sog_kn
            )));
        }
        if !(0.0..=360.0).contains(&c.cog_deg) {
            return Err(invalid(format!(
                "simulator course must be 0 to 360 degrees, got {}",
                c.cog_deg
            )));
        }
        if !((-90.0..=90.0).contains(&c.start.lat) && (-180.0..=180.0).contains(&c.start.lon)) {
            return Err(invalid(format!(
                "simulator start {}, {} is not a position",
                c.start.lat, c.start.lon
            )));
        }
        Ok(SimConfig {
            start: c.start.into(),
            sog_kn: c.sog_kn,
            cog_deg: c.cog_deg,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorStateKind {
    Disarmed,
    Watching,
    Dragging,
    GpsLost,
    PoorAccuracy,
    /// A saved watch came back on a device that never runs the anchor
    /// watch (a phone or tablet). An alarm until the crew stops it.
    NotOnThisDevice,
}

/// Anchor watch state. Which fields are set depends on `kind`:
/// Watching and Dragging: `distance_m`, `bearing_deg`;
/// GpsLost: `since_ms`; PoorAccuracy: `accuracy_m` (`None` when the GPS
/// reported no usable accuracy). GpsLost and PoorAccuracy also carry the
/// last good `distance_m` and `bearing_deg`, if there was a good fix.
#[derive(Debug, Clone)]
pub struct AnchorStateDto {
    pub kind: AnchorStateKind,
    /// True for Dragging, GpsLost, PoorAccuracy and NotOnThisDevice: sound
    /// the alarm.
    pub is_alarm: bool,
    pub distance_m: Option<f64>,
    pub bearing_deg: Option<f64>,
    pub since_ms: Option<i64>,
    pub accuracy_m: Option<f64>,
}

/// The engine uses `f64::MAX` for "no accuracy reported" (and a bad value
/// may be NaN or infinite): that is `None` for Dart.
fn known_accuracy(accuracy_m: f64) -> Option<f64> {
    Some(accuracy_m).filter(|a| a.is_finite() && *a < f64::MAX)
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
                d.distance_m = distance_m;
                d.bearing_deg = bearing_deg;
            }
            AnchorState::Dragging {
                distance_m,
                bearing_deg,
            } => {
                d.kind = AnchorStateKind::Dragging;
                d.distance_m = Some(distance_m);
                d.bearing_deg = Some(bearing_deg);
            }
            AnchorState::GpsLost {
                since,
                distance_m,
                bearing_deg,
            } => {
                d.kind = AnchorStateKind::GpsLost;
                d.since_ms = Some(since.timestamp_millis());
                d.distance_m = distance_m;
                d.bearing_deg = bearing_deg;
            }
            AnchorState::PoorAccuracy {
                accuracy_m,
                distance_m,
                bearing_deg,
            } => {
                d.kind = AnchorStateKind::PoorAccuracy;
                d.accuracy_m = known_accuracy(accuracy_m);
                d.distance_m = distance_m;
                d.bearing_deg = bearing_deg;
            }
            AnchorState::NotOnThisDevice => d.kind = AnchorStateKind::NotOnThisDevice,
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
    /// `btw_deg` as a magnetic bearing; `None` with no variation or in the
    /// blackout zone.
    pub btw_mag_deg: Option<f64>,
    pub var: Option<VariationDto>,
}

impl From<FollowStatus> for FollowStatusDto {
    fn from(s: FollowStatus) -> Self {
        let btw_mag_deg = s.var.as_ref().and_then(|v| v.to_magnetic(s.btw_deg));
        FollowStatusDto {
            next_index: u32::try_from(s.next_index).unwrap_or(u32::MAX),
            next_name: s.next_name,
            dtw_nm: s.dtw_nm,
            btw_deg: s.btw_deg,
            xte_nm: s.xte_nm,
            eta_ms: s.eta.map(|t| t.timestamp_millis()),
            finished: s.finished,
            btw_mag_deg,
            var: s.var.map(Into::into),
        }
    }
}

// Magnetic variation.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MagZoneDto {
    Normal,
    Caution,
    Blackout,
}

impl From<MagZone> for MagZoneDto {
    fn from(z: MagZone) -> Self {
        match z {
            MagZone::Normal => MagZoneDto::Normal,
            MagZone::Caution => MagZoneDto::Caution,
            MagZone::Blackout => MagZoneDto::Blackout,
        }
    }
}

/// The variation at a place and time. `uncertainty_deg` can be infinite or
/// NaN in the blackout zone.
#[derive(Debug, Clone, PartialEq)]
pub struct VariationDto {
    /// Degrees, east positive.
    pub var_deg: f64,
    pub annual_change_deg: f64,
    pub zone: MagZoneDto,
    pub uncertainty_deg: f64,
    pub manual: bool,
    pub expired: bool,
    pub date_suspect: bool,
    pub model_name: String,
}

impl From<Variation> for VariationDto {
    fn from(v: Variation) -> Self {
        VariationDto {
            var_deg: v.var_deg,
            annual_change_deg: v.annual_change_deg,
            zone: v.zone.into(),
            uncertainty_deg: v.uncertainty_deg,
            manual: v.manual,
            expired: v.expired,
            date_suspect: v.date_suspect,
            model_name: v.model_name,
        }
    }
}

/// The magnetic model in use.
#[derive(Debug, Clone)]
pub struct ModelInfoDto {
    pub name: String,
    pub epoch: f64,
    pub coef_date: String,
    pub valid_to_year: f64,
    /// The user's own `WMM.COF` is in use.
    pub from_file: bool,
    /// Why the user's file was not used on start.
    pub file_error: Option<String>,
}

impl From<ModelInfo> for ModelInfoDto {
    fn from(m: ModelInfo) -> Self {
        ModelInfoDto {
            name: m.name,
            epoch: m.epoch,
            coef_date: m.coef_date,
            valid_to_year: m.valid_to_year,
            from_file: m.source == ModelSource::File,
            file_error: m.file_error,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKindDto {
    Bsb,
    MbTiles,
    Basemap,
    /// An S-57 vector chart (ENC base cell).
    Enc,
    /// A CM93 chart set (not official).
    Cm93,
}

#[frb]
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
    /// For a CM93 set: how many of its areas have a position offset. 0 for
    /// every other chart.
    #[frb(default = 0)]
    pub adjusted_areas: u32,
}

/// `adjusted_areas` for a chart: only a CM93 set has any; `count` is not
/// called for other charts.
fn adjusted_areas_of(kind: ChartKind, count: impl FnOnce() -> u32) -> u32 {
    if kind == ChartKind::Cm93 { count() } else { 0 }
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
                ChartKind::Enc => ChartKindDto::Enc,
                ChartKind::Cm93 => ChartKindDto::Cm93,
            },
            south: c.bounds.south,
            west: c.bounds.west,
            north: c.bounds.north,
            east: c.bounds.east,
            scale: c.scale,
            adjusted_areas: 0,
        }
    }
}

/// S-52 display category: the most detailed category drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayCategoryDto {
    Base,
    Standard,
    Other,
}

impl From<DisplayCategory> for DisplayCategoryDto {
    fn from(c: DisplayCategory) -> Self {
        match c {
            DisplayCategory::Base => DisplayCategoryDto::Base,
            DisplayCategory::Standard => DisplayCategoryDto::Standard,
            DisplayCategory::Other => DisplayCategoryDto::Other,
        }
    }
}

impl From<DisplayCategoryDto> for DisplayCategory {
    fn from(c: DisplayCategoryDto) -> Self {
        match c {
            DisplayCategoryDto::Base => DisplayCategory::Base,
            DisplayCategoryDto::Standard => DisplayCategory::Standard,
            DisplayCategoryDto::Other => DisplayCategory::Other,
        }
    }
}

/// The S-52 display settings: contour depths in metres, the display
/// category and which text is drawn.
///
/// `#[frb]` here lets the fields carry `#[frb(default = ..)]`.
#[frb]
#[derive(Debug, Clone, PartialEq)]
pub struct S52SettingsDto {
    pub shallow_m: f64,
    pub safety_m: f64,
    pub deep_m: f64,
    pub category: DisplayCategoryDto,
    pub text: bool,
    /// Buoy and beacon names. Optional in Dart (default off), so callers
    /// written before it still build.
    #[frb(default = false)]
    pub show_names: bool,
    /// Light descriptions. Optional in Dart (default off).
    #[frb(default = false)]
    pub show_light_descriptions: bool,
    /// Depth numbers below the detail All. Optional in Dart (default off).
    #[frb(default = false)]
    pub show_soundings: bool,
}

impl From<S52Settings> for S52SettingsDto {
    fn from(s: S52Settings) -> Self {
        S52SettingsDto {
            shallow_m: s.shallow_m,
            safety_m: s.safety_m,
            deep_m: s.deep_m,
            category: s.category.into(),
            text: s.text,
            show_names: s.show_names,
            show_light_descriptions: s.show_light_descriptions,
            show_soundings: s.show_soundings,
        }
    }
}

impl From<S52SettingsDto> for S52Settings {
    fn from(s: S52SettingsDto) -> Self {
        S52Settings {
            shallow_m: s.shallow_m,
            safety_m: s.safety_m,
            deep_m: s.deep_m,
            category: s.category.into(),
            text: s.text,
            show_names: s.show_names,
            show_light_descriptions: s.show_light_descriptions,
            show_soundings: s.show_soundings,
        }
    }
}

/// One symbol of the S-52 atlas. Its sprite is the rect `x, y, w, h` (atlas
/// pixels); the pivot (pixels from the rect's top-left) goes on the
/// symbol's point; the sprite is drawn `width_mm` by `height_mm` (times
/// px_per_mm for pixels). Draw lists give symbols already turned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct S52SymbolDto {
    pub id: u16,
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub pivot_x: i16,
    pub pivot_y: i16,
    pub width_mm: f32,
    pub height_mm: f32,
}

impl From<(u16, [u16; 4], [i16; 2], [f32; 2])> for S52SymbolDto {
    fn from((id, rect, pivot, size_mm): (u16, [u16; 4], [i16; 2], [f32; 2])) -> Self {
        S52SymbolDto {
            id,
            x: rect[0],
            y: rect[1],
            w: rect[2],
            h: rect[3],
            pivot_x: pivot[0],
            pivot_y: pivot[1],
            width_mm: size_mm[0],
            height_mm: size_mm[1],
        }
    }
}

/// One attribute of a chart object: acronym, readable name, decoded value.
#[derive(Debug, Clone)]
pub struct ObjectAttributeDto {
    pub acronym: String,
    pub name: String,
    pub value: String,
}

impl From<ObjectAttribute> for ObjectAttributeDto {
    fn from(a: ObjectAttribute) -> Self {
        ObjectAttributeDto {
            acronym: a.acronym,
            name: a.name,
            value: a.value,
        }
    }
}

/// One chart object under a point. `class_acronym` is the object class
/// (`BOYLAT`; `class` is a Dart keyword); `prim` is "point", "line" or
/// "area"; `name` is OBJNAM; `text` the TXTDSC/NTXTDS file's text.
#[frb]
#[derive(Debug, Clone)]
pub struct ChartObjectDto {
    pub class_acronym: String,
    pub class_name: String,
    pub name: Option<String>,
    pub prim: String,
    pub attributes: Vec<ObjectAttributeDto>,
    pub text: Option<String>,
    /// For a CM93 object: its index in [`ObjectsAtDto::areas`].
    pub area_index: Option<u32>,
    /// What a person calls it: "Red buoy", or else the class name.
    pub kind: Option<String>,
    /// The lights at its place, each as on a paper chart.
    #[frb(default = "const []")]
    pub light_lines: Vec<String>,
    /// VALSOU, metres: the depth over a wreck, rock or obstruction.
    pub sounding_m: Option<f64>,
    /// A danger or a rule about the place: told whatever the tap was for.
    #[frb(default = false)]
    pub notice: bool,
    /// A wreck, rock or obstruction whose depth the chart does not give.
    #[frb(default = false)]
    pub depth_unknown: bool,
    /// How it sits to the water ("Covers and uncovers"), if the chart says.
    pub water_level: Option<String>,
}

impl From<ChartObject> for ChartObjectDto {
    fn from(o: ChartObject) -> Self {
        ChartObjectDto {
            class_acronym: o.class,
            class_name: o.class_name,
            name: o.name,
            prim: match o.prim {
                Prim::Point => "point",
                Prim::Line => "line",
                Prim::Area => "area",
            }
            .to_string(),
            attributes: o.attributes.into_iter().map(Into::into).collect(),
            text: o.text,
            area_index: o.area.and_then(|i| u32::try_from(i).ok()),
            kind: Some(o.kind),
            light_lines: o.light_lines,
            sounding_m: o.sounding_m,
            notice: o.notice,
            depth_unknown: o.depth_unknown,
            water_level: o.water_level,
        }
    }
}

/// The cell the objects come from. `scale` is null when the cell gives
/// none. `warning` is set when the cell is cancelled or some of its
/// updates could not be applied.
#[derive(Debug, Clone)]
pub struct CellSummaryDto {
    pub name: String,
    pub edition: u32,
    pub update: u32,
    pub issue_date: String,
    pub scale: Option<u32>,
    pub warning: Option<String>,
    /// For a CM93 cell: "CM93 (not official), {level} {cell}, {year}".
    pub source_label: Option<String>,
}

impl From<CellSummary> for CellSummaryDto {
    fn from(c: CellSummary) -> Self {
        CellSummaryDto {
            name: c.name,
            edition: c.edition,
            update: c.update,
            issue_date: c.issue_date,
            scale: c.scale,
            warning: c.warning,
            source_label: c.source_label,
        }
    }
}

/// A CM93 data area: the unit a position offset is saved for. `wgs_east_m`
/// and `wgs_north_m` are the chart's own WGS 84 shift, null when it gives
/// none; it is shown, not applied.
#[derive(Debug, Clone, PartialEq)]
pub struct Cm93AreaDto {
    pub key: String,
    pub label: String,
    pub scale: u32,
    pub year: u32,
    pub east_m: f64,
    pub north_m: f64,
    pub wgs_east_m: Option<f64>,
    pub wgs_north_m: Option<f64>,
}

impl From<Cm93AreaInfo> for Cm93AreaDto {
    fn from(a: Cm93AreaInfo) -> Self {
        Cm93AreaDto {
            key: a.key,
            label: a.label,
            scale: a.scale,
            year: a.year,
            east_m: a.east_m,
            north_m: a.north_m,
            wgs_east_m: a.wgs_shift_m.map(|(e, _)| e),
            wgs_north_m: a.wgs_shift_m.map(|(_, n)| n),
        }
    }
}

/// What a tap on a vector chart finds; `cell` is null when nothing was.
#[frb]
#[derive(Debug, Clone)]
pub struct ObjectsAtDto {
    pub cell: Option<CellSummaryDto>,
    pub objects: Vec<ChartObjectDto>,
    /// The CM93 areas the objects refer to (by `area_index`).
    #[frb(default = "const []")]
    pub areas: Vec<Cm93AreaDto>,
    /// The index in `objects` of the one the tap was for; null in open
    /// water.
    pub main: Option<u32>,
    /// The tap was on something drawn, not only land, a depth or the
    /// chart's own metadata.
    #[frb(default = false)]
    pub on_object: bool,
    /// The depth at the point, metres; null when the chart does not say.
    /// `depth_max_m` alone is null when only the least depth is known.
    pub depth_min_m: Option<f64>,
    pub depth_max_m: Option<f64>,
}

impl From<ObjectsAt> for ObjectsAtDto {
    fn from(o: ObjectsAt) -> Self {
        ObjectsAtDto {
            cell: o.cell.map(Into::into),
            objects: o.objects.into_iter().map(Into::into).collect(),
            areas: o.areas.into_iter().map(Into::into).collect(),
            main: o.main.and_then(|i| u32::try_from(i).ok()),
            on_object: o.on_object,
            depth_min_m: o.depth.map(|d| d.min_m),
            depth_max_m: o.depth.and_then(|d| d.max_m),
        }
    }
}

/// A chart file or folder that could not be read.
#[derive(Debug, Clone)]
pub struct ChartErrorDto {
    pub path: String,
    pub message: String,
    /// A saved folder the platform does not let the app read (a v0.1.0
    /// folder on Android 11 or later), not a broken file. The app offers
    /// to import it instead.
    pub no_access: bool,
    /// What is wrong, so the app never reads `message` to decide.
    pub kind: ChartProblemDto,
}

/// The kind of a chart error (the engine's `ChartProblem`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartProblemDto {
    PartlyDamaged,
    Unreadable,
    Unsupported,
    Cancelled,
    UpdateIgnored,
    Missing,
    NoAccess,
    Other,
}

impl From<ChartProblem> for ChartProblemDto {
    fn from(p: ChartProblem) -> Self {
        match p {
            ChartProblem::PartlyDamaged => Self::PartlyDamaged,
            ChartProblem::Unreadable => Self::Unreadable,
            ChartProblem::Unsupported => Self::Unsupported,
            ChartProblem::Cancelled => Self::Cancelled,
            ChartProblem::UpdateIgnored => Self::UpdateIgnored,
            ChartProblem::Missing => Self::Missing,
            ChartProblem::NoAccess => Self::NoAccess,
            ChartProblem::Other => Self::Other,
        }
    }
}

fn chart_errors(v: Vec<(PathBuf, String)>) -> Vec<ChartErrorDto> {
    v.into_iter()
        .map(|(p, message)| ChartErrorDto {
            path: p.to_string_lossy().into_owned(),
            no_access: message.starts_with(NO_ACCESS_PREFIX),
            kind: chart_problem(&message).into(),
            message,
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct WaypointDto {
    pub id: String,
    pub name: String,
    pub pos: LatLonDto,
    /// Chart symbol name; `None` for a plain mark.
    pub sym: Option<String>,
    pub note: Option<String>,
    /// When the mark was made (ms since 1970 UTC); `None` if unknown.
    pub created_ms: Option<i64>,
}

impl From<Waypoint> for WaypointDto {
    fn from(w: Waypoint) -> Self {
        WaypointDto {
            id: w.id.to_string(),
            name: w.name,
            pos: w.pos.into(),
            sym: w.sym,
            note: w.note,
            created_ms: w.created.map(|t| t.timestamp_millis()),
        }
    }
}

/// Some marks and how many there are in all (more than are listed when the
/// list was capped or paged).
#[derive(Debug, Clone)]
pub struct MarkListDto {
    pub marks: Vec<WaypointDto>,
    pub total: u32,
}

impl MarkListDto {
    fn new(marks: Vec<Waypoint>, total: usize) -> Self {
        MarkListDto {
            marks: marks.into_iter().map(Into::into).collect(),
            total: u32::try_from(total).unwrap_or(u32::MAX),
        }
    }
}

/// A group of marks that share a cell on the screen. `east` may be above
/// 180 when the group passes the date line.
#[derive(Debug, Clone)]
pub struct MarkClusterDto {
    pub center: LatLonDto,
    pub count: u32,
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

/// A mark, or a cluster: exactly one of the two is set. (A struct, not an
/// enum with fields: that needs the `freezed` package.)
#[derive(Debug, Clone)]
pub struct MarkItemDto {
    pub mark: Option<WaypointDto>,
    pub cluster: Option<MarkClusterDto>,
}

/// What the chart draws, and how many marks the view holds in all.
#[derive(Debug, Clone)]
pub struct MarksInViewDto {
    pub items: Vec<MarkItemDto>,
    pub total: u32,
}

/// One page of route summaries and the number of routes in all.
#[derive(Debug, Clone)]
pub struct RouteListDto {
    pub routes: Vec<RouteSummaryDto>,
    pub total: u32,
}

impl TryFrom<WaypointDto> for Waypoint {
    type Error = BridgeError;
    fn try_from(w: WaypointDto) -> Result<Self, BridgeError> {
        Ok(Waypoint {
            id: parse_id(&w.id)?,
            name: w.name,
            pos: w.pos.into(),
            sym: w.sym,
            note: w.note,
            created: w.created_ms.map(from_ms).transpose()?,
            eta: None,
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

/// `#[frb]` here lets the fields carry `#[frb(default = ..)]`.
#[frb]
#[derive(Debug, Clone)]
pub struct TrackPointDto {
    pub pos: LatLonDto,
    /// `None` for an imported point without a time.
    pub time_ms: Option<i64>,
    /// Points of one segment are joined; there is a gap between segments.
    #[frb(default = 0)]
    pub segment: u32,
}

impl From<TrackPoint> for TrackPointDto {
    fn from(p: TrackPoint) -> Self {
        TrackPointDto {
            pos: p.pos.into(),
            time_ms: p.time.map(|t| t.timestamp_millis()),
            segment: p.segment,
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
    pub ended_ms: Option<i64>,
    pub length_nm: f64,
    pub points: u32,
}

impl From<TrackSummary> for TrackSummaryDto {
    fn from(t: TrackSummary) -> Self {
        TrackSummaryDto {
            id: t.id.to_string(),
            name: t.name,
            started_ms: t.started.timestamp_millis(),
            ended_ms: t.ended.map(|e| e.timestamp_millis()),
            length_nm: t.length_nm,
            points: u32::try_from(t.points).unwrap_or(u32::MAX),
        }
    }
}

// GPX.

#[derive(Debug, Clone)]
pub struct PreviewItemDto {
    pub index: u32,
    pub name: String,
    pub points: u32,
    pub skip_reason: Option<String>,
}

impl From<dhruva_engine::PreviewItem> for PreviewItemDto {
    fn from(i: dhruva_engine::PreviewItem) -> Self {
        PreviewItemDto {
            index: u32::try_from(i.index).unwrap_or(u32::MAX),
            name: i.name,
            points: u32::try_from(i.points).unwrap_or(u32::MAX),
            skip_reason: i.skip_reason,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GpxPreviewDto {
    pub file_name: String,
    pub waypoints: Vec<PreviewItemDto>,
    pub routes: Vec<PreviewItemDto>,
    pub tracks: Vec<PreviewItemDto>,
    pub problems: Vec<String>,
    pub truncated: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GpxSelectionDto {
    pub waypoints: Vec<u32>,
    pub routes: Vec<u32>,
    pub tracks: Vec<u32>,
}

impl From<GpxSelectionDto> for dhruva_engine::GpxSelection {
    fn from(s: GpxSelectionDto) -> Self {
        let idx = |v: Vec<u32>| v.into_iter().map(|i| i as usize).collect();
        dhruva_engine::GpxSelection {
            waypoints: idx(s.waypoints),
            routes: idx(s.routes),
            tracks: idx(s.tracks),
        }
    }
}

impl From<dhruva_engine::GpxPreview> for GpxPreviewDto {
    fn from(p: dhruva_engine::GpxPreview) -> Self {
        let items = |v: Vec<dhruva_engine::PreviewItem>| v.into_iter().map(Into::into).collect();
        GpxPreviewDto {
            file_name: p.file_name,
            waypoints: items(p.waypoints),
            routes: items(p.routes),
            tracks: items(p.tracks),
            problems: p.problems,
            truncated: p.truncated,
        }
    }
}

/// A box on the globe; `west > east` crosses 180 degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundsDto {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

impl From<dhruva_core::Bounds> for BoundsDto {
    fn from(b: dhruva_core::Bounds) -> Self {
        BoundsDto {
            south: b.south,
            west: b.west,
            north: b.north,
            east: b.east,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GpxImportReportDto {
    pub waypoints: u32,
    pub routes: u32,
    pub tracks: u32,
    pub skipped: Vec<String>,
    /// How many items or points were really left out.
    pub skipped_count: u32,
    pub bounds: Option<BoundsDto>,
    pub truncated: Option<String>,
}

impl From<dhruva_engine::GpxImportReport> for GpxImportReportDto {
    fn from(r: dhruva_engine::GpxImportReport) -> Self {
        let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        GpxImportReportDto {
            waypoints: n(r.waypoints),
            routes: n(r.routes),
            tracks: n(r.tracks),
            skipped: r.skipped,
            skipped_count: n(r.skipped_count),
            bounds: r.bounds.map(Into::into),
            truncated: r.truncated,
        }
    }
}

/// How big an export would be, and whether Dhruva could read it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpxExportCheckDto {
    pub points: u32,
    /// The most track points one file may hold.
    pub limit: u32,
    pub too_many: bool,
}

fn export_check(points: usize) -> GpxExportCheckDto {
    let limit = dhruva_engine::gpx::TRACK_POINT_LIMIT;
    GpxExportCheckDto {
        points: u32::try_from(points).unwrap_or(u32::MAX),
        limit: u32::try_from(limit).unwrap_or(u32::MAX),
        too_many: points > limit,
    }
}

/// What to export. `None` means all of that kind.
#[derive(Debug, Clone)]
pub struct ExportSelectionDto {
    pub waypoints: Option<Vec<String>>,
    pub routes: Option<Vec<String>>,
    pub tracks: Option<Vec<String>>,
}

impl TryFrom<ExportSelectionDto> for dhruva_engine::ExportSelection {
    type Error = BridgeError;
    fn try_from(s: ExportSelectionDto) -> Result<Self, BridgeError> {
        let ids = |v: Option<Vec<String>>| {
            v.map(|v| {
                v.iter()
                    .map(|id| parse_id(id))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()
        };
        Ok(dhruva_engine::ExportSelection {
            waypoints: ids(s.waypoints)?,
            routes: ids(s.routes)?,
            tracks: ids(s.tracks)?,
        })
    }
}

// Man overboard.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobCauseKind {
    Press,
    GpsLost,
    PoorAccuracy,
    StateLost,
}

/// One reason the MOB alarm is on, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct MobCauseDto {
    pub kind: MobCauseKind,
    pub acknowledged: bool,
    /// When the cause was raised (GpsLost only).
    pub since_ms: Option<i64>,
    /// The poor accuracy (PoorAccuracy only).
    pub accuracy_m: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MobMarkDto {
    pub id: String,
    pub number: u32,
    pub pressed_at_ms: i64,
    /// `None` while the position is pending.
    pub pos: Option<LatLonDto>,
    /// Whole seconds from the press to the fix that filled it, when > 0.
    pub filled_late_s: Option<i64>,
    /// The user placed this mark by hand (it was pending). It has no
    /// "filled late" delay.
    pub placed_by_hand: bool,
    /// The mark was moved after it had a position (its history is not
    /// empty). It has no "filled late" delay either.
    pub moved_by_hand: bool,
    pub simulated: bool,
    pub accuracy_m: Option<f64>,
    pub last_known: Option<LatLonDto>,
    /// Whole seconds from the last known fix to the press.
    pub last_known_age_s: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MobGuidanceDto {
    pub distance_nm: f64,
    pub bearing_deg: f64,
    pub bearing_mag_deg: Option<f64>,
    pub var: Option<VariationDto>,
    pub boat: LatLonDto,
    pub cog_deg: Option<f64>,
    pub sog_kn: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MobStateDto {
    pub active: bool,
    pub marks: Vec<MobMarkDto>,
    pub target_id: Option<String>,
    pub guidance: Option<MobGuidanceDto>,
    pub causes: Vec<MobCauseDto>,
    pub sounding: bool,
    pub elapsed_s: i64,
    /// Counts the engine's MOB ticks; user actions leave it unchanged. The
    /// app's proof the engine's MOB stage is alive.
    pub tick_seq: i64,
    pub save_error: Option<String>,
    pub restored: bool,
    pub simulator_note: bool,
    pub suspended_route: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MobClearReportDto {
    pub saved: u32,
    pub skipped: Vec<u32>,
    pub resume_route_name: Option<String>,
    pub track: MobClearTrackDto,
}

/// The man overboard track that Clear stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MobClearTrackDto {
    /// Nothing to say: no such track was stopped, or it has no points.
    None,
    /// Stopped, and saved.
    Saved,
    /// Stopped; not all of it is saved yet.
    NotYet,
}

impl From<MobClearTrack> for MobClearTrackDto {
    fn from(t: MobClearTrack) -> Self {
        match t {
            MobClearTrack::None => MobClearTrackDto::None,
            MobClearTrack::Saved => MobClearTrackDto::Saved,
            MobClearTrack::NotYet => MobClearTrackDto::NotYet,
        }
    }
}

impl From<MobCause> for MobCauseDto {
    fn from(c: MobCause) -> Self {
        let (kind, since_ms, accuracy_m) = match c {
            MobCause::Press => (MobCauseKind::Press, None, None),
            MobCause::GpsLost { since } => {
                (MobCauseKind::GpsLost, Some(since.timestamp_millis()), None)
            }
            MobCause::PoorAccuracy { accuracy_m } => {
                (MobCauseKind::PoorAccuracy, None, known_accuracy(accuracy_m))
            }
            MobCause::StateLost => (MobCauseKind::StateLost, None, None),
        };
        MobCauseDto {
            kind,
            acknowledged: false,
            since_ms,
            accuracy_m,
        }
    }
}

impl From<MobMark> for MobMarkDto {
    fn from(m: MobMark) -> Self {
        // Whole seconds, on the receive clock, as the clear note counts them.
        let placed_by_hand = m.origin == dhruva_engine::MarkOrigin::Placed;
        let moved_by_hand = !m.history.is_empty();
        let filled_late_s = m
            .filled_at
            .map(|f| (f - m.pressed_at).num_seconds())
            .filter(|s| *s > 0 && !placed_by_hand && !moved_by_hand);
        MobMarkDto {
            id: m.id.to_string(),
            number: m.number,
            pressed_at_ms: m.pressed_at.timestamp_millis(),
            pos: m.pos.map(Into::into),
            filled_late_s,
            placed_by_hand,
            moved_by_hand,
            simulated: m.source == Some(FixSource::Simulator),
            accuracy_m: m.accuracy_m,
            last_known_age_s: m
                .last_known
                .as_ref()
                .map(|lk| (m.pressed_at - lk.received_at).num_seconds().max(0)),
            last_known: m.last_known.map(|lk| lk.pos.into()),
        }
    }
}

impl From<dhruva_engine::Guidance> for MobGuidanceDto {
    fn from(g: dhruva_engine::Guidance) -> Self {
        MobGuidanceDto {
            distance_nm: g.distance_nm,
            bearing_deg: g.bearing_deg,
            bearing_mag_deg: g.bearing_mag_deg,
            var: g.var.map(Into::into),
            boat: g.boat.into(),
            cog_deg: g.cog_deg,
            sog_kn: g.sog_kn,
        }
    }
}

impl From<MobState> for MobStateDto {
    fn from(s: MobState) -> Self {
        match s {
            MobState::Inactive => MobStateDto {
                active: false,
                marks: Vec::new(),
                target_id: None,
                guidance: None,
                causes: Vec::new(),
                sounding: false,
                elapsed_s: 0,
                tick_seq: 0,
                save_error: None,
                restored: false,
                simulator_note: false,
                suspended_route: None,
            },
            MobState::Active(a) => MobStateDto {
                active: true,
                marks: a.marks.into_iter().map(Into::into).collect(),
                target_id: a.target.map(|t| t.to_string()),
                guidance: a.guidance.map(Into::into),
                causes: a
                    .causes
                    .into_iter()
                    .map(|c| MobCauseDto {
                        acknowledged: c.acknowledged,
                        ..c.cause.into()
                    })
                    .collect(),
                sounding: a.sounding,
                elapsed_s: a.elapsed_s,
                tick_seq: i64::try_from(a.tick_seq).unwrap_or(i64::MAX),
                save_error: a.save_error,
                restored: a.restored,
                simulator_note: a.simulator_note,
                suspended_route: a.suspended_route,
            },
        }
    }
}

impl From<MobClearReport> for MobClearReportDto {
    fn from(r: MobClearReport) -> Self {
        MobClearReportDto {
            saved: u32::try_from(r.saved.len()).unwrap_or(u32::MAX),
            skipped: r.skipped,
            resume_route_name: r.resume_route.map(|(_, name)| name),
            track: r.track.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineEventKind {
    Fix,
    Anchor,
    /// The position is old, or missing; read `last_fix`, `position_is_old`
    /// and `position_missing` again.
    PositionOld,
    /// `follow` is `None` when no route is followed (or no usable fix yet).
    Follow,
    ChartsChanged,
    /// `mob` is set; sent once a second while a MOB is active, and on
    /// every change.
    Mob,
    /// The tide library finished a (re)load.
    TidesChanged,
    /// Marks, routes or tracks changed (a GPX import). Charts are not
    /// redrawn for it.
    DataChanged,
    /// Bytes of an import copied so far. `import_progress` is set.
    ImportProgress,
    /// An import ended. `import_end` says how.
    ImportEnded,
    /// The main data file became unusable, or usable again. `data_store`
    /// is the reason, or `None` when it is fine.
    DataStore,
    /// Something in the plugin system changed; `plugin` says what.
    Plugins,
    /// A chart download job changed. `download` is the job as it is now.
    Download,
    /// What the GPS source should do changed. `gps_request` is set.
    GpsRequest,
}

/// Smoothed speed and course, for display only.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MotionDto {
    pub sog_kn: Option<f64>,
    /// `None` while the course is hidden (slow or no course yet).
    pub cog_deg: Option<f64>,
    /// The last course that was shown, kept while the course is hidden.
    pub last_cog_deg: Option<f64>,
}

impl From<dhruva_engine::motion::Motion> for MotionDto {
    fn from(m: dhruva_engine::motion::Motion) -> Self {
        MotionDto {
            sog_kn: m.sog_kn,
            cog_deg: m.cog_deg,
            last_cog_deg: m.last_cog_deg,
        }
    }
}

/// What the GPS source should do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpsRequestDto {
    pub interval_ms: u32,
    /// A track is recording: keep the GPS running with the screen off.
    pub recording: bool,
    /// A route is followed: keep the GPS running with the screen off.
    pub following: bool,
}

impl From<dhruva_engine::GpsRequest> for GpsRequestDto {
    fn from(r: dhruva_engine::GpsRequest) -> Self {
        GpsRequestDto {
            interval_ms: r.interval_ms,
            recording: r.recording,
            following: r.following,
        }
    }
}

/// Which kind of thing keeps the main data file closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataStoreCauseDto {
    /// The first try at opening it has not ended.
    Opening,
    Damaged,
    InUse,
    Other,
}

impl From<DataStoreCause> for DataStoreCauseDto {
    fn from(c: DataStoreCause) -> Self {
        match c {
            DataStoreCause::Opening => DataStoreCauseDto::Opening,
            DataStoreCause::Damaged => DataStoreCauseDto::Damaged,
            DataStoreCause::InUse => DataStoreCauseDto::InUse,
            DataStoreCause::Other => DataStoreCauseDto::Other,
        }
    }
}

/// Why the main data file (marks, routes, tracks) cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataStoreErrorDto {
    /// The technical reason, for Details. The app picks its words by
    /// `cause` and never reads this text.
    pub message: String,
    /// Whether "Start new" may be offered.
    pub can_start_new: bool,
    pub cause: DataStoreCauseDto,
}

impl From<DataStoreError> for DataStoreErrorDto {
    fn from(e: DataStoreError) -> Self {
        DataStoreErrorDto {
            message: e.message,
            can_start_new: e.can_start_new,
            cause: e.cause.into(),
        }
    }
}

/// One engine event. `fix` is set for Fix, `anchor` for Anchor, `follow`
/// (maybe) for Follow.
#[derive(Debug, Clone)]
pub struct EngineEventDto {
    pub kind: EngineEventKind,
    pub fix: Option<PositionFixDto>,
    pub anchor: Option<AnchorStateDto>,
    pub follow: Option<FollowStatusDto>,
    /// Variation at the boat (Fix only).
    pub var: Option<VariationDto>,
    /// The fix's course as a magnetic bearing (Fix only; `None` with no
    /// course, no variation or in the blackout zone).
    pub cog_mag_deg: Option<f64>,
    /// The smoothed speed and course to show (Fix only).
    pub shown: Option<MotionDto>,
    /// The MOB state (Mob only).
    pub mob: Option<MobStateDto>,
    /// The data file problem, if any (DataStore only).
    pub data_store: Option<DataStoreErrorDto>,
    /// What changed in the plugin system (Plugins only).
    pub plugin: Option<PluginEventDto>,
    /// How far an import has copied (ImportProgress only).
    pub import_progress: Option<ImportProgressDto>,
    /// How an import ended (ImportEnded only).
    pub import_end: Option<ImportEndDto>,
    /// The download job that changed (Download only).
    pub download: Option<DownloadJobDto>,
    /// What the GPS source should do (GpsRequest only).
    pub gps_request: Option<GpsRequestDto>,
}

/// Bytes copied so far in the open import `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProgressDto {
    pub id: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

/// How import `id` ended. At most one of `done` and `cancelled` is true; with
/// neither it stopped and can resume (`why` names the file and the problem
/// when it failed; none for a stop the user or Android asked for).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportEndDto {
    pub id: String,
    /// The set is in place; `dest` is its folder.
    pub done: bool,
    /// Cancelled: the staging folder is gone.
    pub cancelled: bool,
    pub why: Option<String>,
    pub dest: Option<String>,
}

impl ImportEndDto {
    fn new(id: String, end: JobEnd) -> Self {
        let mut d = ImportEndDto {
            id,
            done: false,
            cancelled: false,
            why: None,
            dest: None,
        };
        match end {
            JobEnd::Done(dest) => {
                d.done = true;
                d.dest = Some(dest.to_string_lossy().into_owned());
            }
            JobEnd::Stopped(why) => d.why = why,
            JobEnd::Cancelled => d.cancelled = true,
        }
        d
    }
}

impl From<EngineEvent> for EngineEventDto {
    fn from(e: EngineEvent) -> Self {
        let mut d = EngineEventDto {
            kind: EngineEventKind::ChartsChanged,
            fix: None,
            anchor: None,
            follow: None,
            var: None,
            cog_mag_deg: None,
            shown: None,
            mob: None,
            data_store: None,
            plugin: None,
            import_progress: None,
            import_end: None,
            download: None,
            gps_request: None,
        };
        match e {
            EngineEvent::Fix { fix: f, var, shown } => {
                d.kind = EngineEventKind::Fix;
                // The strip shows the smoothed course, so the magnetic
                // course comes from it too.
                d.cog_mag_deg = match (&var, shown.cog_deg) {
                    (Some(v), Some(c)) => v.to_magnetic(c),
                    _ => None,
                };
                d.var = var.map(Into::into);
                d.fix = Some(f.into());
                d.shown = Some(shown.into());
            }
            EngineEvent::PositionOld => d.kind = EngineEventKind::PositionOld,
            EngineEvent::Anchor(s) => {
                d.kind = EngineEventKind::Anchor;
                d.anchor = Some(s.into());
            }
            EngineEvent::Follow(s) => {
                d.kind = EngineEventKind::Follow;
                d.follow = s.map(Into::into);
            }
            EngineEvent::Mob(s) => {
                d.kind = EngineEventKind::Mob;
                d.mob = Some(s.into());
            }
            EngineEvent::ChartsChanged => {}
            EngineEvent::GpsRequest(r) => {
                d.kind = EngineEventKind::GpsRequest;
                d.gps_request = Some(r.into());
            }
            EngineEvent::ImportEnded { id, end } => {
                d.kind = EngineEventKind::ImportEnded;
                d.import_end = Some(ImportEndDto::new(id, end));
            }
            EngineEvent::ImportProgress {
                id,
                bytes_done,
                bytes_total,
            } => {
                d.kind = EngineEventKind::ImportProgress;
                d.import_progress = Some(ImportProgressDto {
                    id,
                    bytes_done,
                    bytes_total,
                });
            }
            EngineEvent::DataChanged => d.kind = EngineEventKind::DataChanged,
            EngineEvent::DataStore(e) => {
                d.kind = EngineEventKind::DataStore;
                d.data_store = e.map(Into::into);
            }
            EngineEvent::TidesChanged => d.kind = EngineEventKind::TidesChanged,
            EngineEvent::Plugins(ev) => {
                d.kind = EngineEventKind::Plugins;
                d.plugin = Some(ev.into());
            }
            EngineEvent::Download(j) => {
                d.kind = EngineEventKind::Download;
                d.download = Some(j.into());
            }
        }
        d
    }
}

/// Forward events from `rx` to `send` on a thread made by `builder`, until
/// the engine goes away or `send` returns false.
fn forward_events(
    builder: std::thread::Builder,
    rx: std::sync::mpsc::Receiver<EngineEvent>,
    mut send: impl FnMut(EngineEventDto) -> bool + Send + 'static,
) -> Result<(), BridgeError> {
    builder
        .spawn(move || {
            while let Ok(ev) = rx.recv() {
                if !send(ev.into()) {
                    return;
                }
            }
        })
        .map(drop)
        .map_err(|e| BridgeError {
            kind: BridgeErrorKind::Store,
            message: format!("cannot start the engine events thread: {e}"),
        })
}

// Chart groups.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupElementDto {
    pub path: String,
    pub excluded: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartGroupDto {
    pub id: String,
    pub name: String,
    pub elements: Vec<GroupElementDto>,
}

impl From<ChartGroup> for ChartGroupDto {
    fn from(g: ChartGroup) -> Self {
        ChartGroupDto {
            id: g.id,
            name: g.name,
            elements: g
                .elements
                .into_iter()
                .map(|e| GroupElementDto {
                    path: e.path.to_string_lossy().into_owned(),
                    excluded: e
                        .excluded
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect(),
                })
                .collect(),
        }
    }
}

impl From<ChartGroupDto> for ChartGroup {
    fn from(g: ChartGroupDto) -> Self {
        ChartGroup {
            id: g.id,
            name: g.name,
            elements: g
                .elements
                .into_iter()
                .map(|e| GroupElement {
                    path: PathBuf::from(e.path),
                    excluded: e.excluded.into_iter().map(PathBuf::from).collect(),
                })
                .collect(),
        }
    }
}

/// Why the active automatic chart group was dropped for All charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupNoticeKind {
    /// Its folder is no longer a chart folder or holds no charts.
    Gone,
    /// Its folder could not be read; the group comes back with the next
    /// good scan.
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupNoticeDto {
    pub kind: GroupNoticeKind,
    pub name: String,
}

impl From<GroupNotice> for GroupNoticeDto {
    fn from(n: GroupNotice) -> Self {
        match n {
            GroupNotice::Gone { name } => GroupNoticeDto {
                kind: GroupNoticeKind::Gone,
                name,
            },
            GroupNotice::Unreadable { name } => GroupNoticeDto {
                kind: GroupNoticeKind::Unreadable,
                name,
            },
        }
    }
}

fn view_area(lat: f64, lon: f64, south: f64, west: f64, north: f64, east: f64, z: u8) -> ViewArea {
    ViewArea {
        centre: LatLon { lat, lon },
        bounds: dhruva_core::Bounds {
            south,
            west,
            north,
            east,
        },
        z,
    }
}

/// How a chart stands in the "Charts on screen" list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartHereStateDto {
    /// Drawn at this zoom.
    On,
    /// On, but drawn only closer in.
    ZoomIn,
    /// Switched off by the user (saved).
    Off,
}

/// What clearing the old chart settings has to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartNoticeDto {
    OrderCleared,
    GroupCleared,
}

#[derive(Debug, Clone)]
pub struct ChartHereDto {
    pub info: ChartInfoDto,
    pub state: ChartHereStateDto,
    /// The folder the chart is in, and its name (the user's, or its own).
    pub folder: String,
    pub folder_name: String,
    /// How many charts that folder holds, on screen or not.
    pub folder_total: u32,
    /// A `type=overlay` pack: drawn on top of the other charts.
    pub on_top: bool,
    /// The town nearest the chart's middle, when one is near.
    pub place: Option<String>,
}

impl From<ChartHere> for ChartHereDto {
    fn from(c: ChartHere) -> Self {
        ChartHereDto {
            info: c.info.into(),
            state: match c.state {
                ChartHereState::On => ChartHereStateDto::On,
                ChartHereState::ZoomIn => ChartHereStateDto::ZoomIn,
                ChartHereState::Off => ChartHereStateDto::Off,
            },
            folder: c.folder.to_string_lossy().into_owned(),
            folder_name: c.folder_name,
            folder_total: c.folder_total,
            on_top: c.on_top,
            place: c.place,
        }
    }
}

/// Why the map may show no chart at a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewCoverageKind {
    /// A chart that is on draws there.
    Shown,
    /// Charts cover the point but draw only from `zoom` in.
    ZoomIn,
    /// Only charts the user switched off cover the point.
    Off,
    /// No chart of the active group covers the point.
    Nothing,
}

/// The card at the top of a chart with nothing to show but the base map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartCardKind {
    /// No chart is loaded at all.
    NoCharts,
    /// Charts are loaded, but none covers the middle of the view.
    NoChartHere,
}

/// A drawn chart tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileDto {
    pub png: Vec<u8>,
    /// False when a chart failed to draw into it (not for damaged data):
    /// the app must not keep it, so the next draw asks again (#110).
    pub complete: bool,
}

impl From<dhruva_engine::Drawn<Vec<u8>>> for TileDto {
    fn from(d: dhruva_engine::Drawn<Vec<u8>>) -> Self {
        TileDto {
            png: d.png,
            complete: d.complete,
        }
    }
}

fn tile_dto(d: dhruva_engine::Drawn<Option<Vec<u8>>>) -> Option<TileDto> {
    d.png.map(|png| TileDto {
        png,
        complete: d.complete,
    })
}

/// One band of the chart stack, top first: a run of folders drawn the same
/// way. Vector bands (ENCs, CM93) come as draw lists; the rest as tiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChartBandDto {
    pub vector: bool,
}

impl From<dhruva_engine::ChartBand> for ChartBandDto {
    fn from(b: dhruva_engine::ChartBand) -> Self {
        ChartBandDto { vector: b.vector }
    }
}

/// A chart folder and its name.
#[derive(Debug, Clone)]
pub struct ChartFolderDto {
    pub path: String,
    pub name: String,
}

/// Where to look to see a pack's charts: see `pack_view`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackViewDto {
    pub lat: f64,
    pub lon: f64,
    pub zoom: u8,
}

#[derive(Debug, Clone)]
pub struct ViewCoverageDto {
    pub kind: ViewCoverageKind,
    /// For `ZoomIn`: the first zoom a chart draws at, the folder of that
    /// chart, and the area its charts that are on span. Else 0, empty.
    pub zoom: u8,
    pub folder: Option<ChartFolderDto>,
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
    /// For `Off`: the folders of the charts switched off here.
    pub off_folders: Vec<ChartFolderDto>,
}

impl From<ViewCoverage> for ViewCoverageDto {
    fn from(v: ViewCoverage) -> Self {
        let mut dto = ViewCoverageDto {
            kind: ViewCoverageKind::Shown,
            zoom: 0,
            folder: None,
            south: 0.0,
            west: 0.0,
            north: 0.0,
            east: 0.0,
            off_folders: Vec::new(),
        };
        let folder = |p: std::path::PathBuf, name: String| ChartFolderDto {
            path: p.to_string_lossy().into_owned(),
            name,
        };
        match v {
            ViewCoverage::Shown => {}
            ViewCoverage::ZoomIn {
                zoom,
                folder: f,
                folder_name,
                bounds,
            } => {
                dto.kind = ViewCoverageKind::ZoomIn;
                dto.zoom = zoom;
                dto.folder = Some(folder(f, folder_name));
                dto.south = bounds.south;
                dto.west = bounds.west;
                dto.north = bounds.north;
                dto.east = bounds.east;
            }
            ViewCoverage::Off { folders } => {
                dto.kind = ViewCoverageKind::Off;
                dto.off_folders = folders.into_iter().map(|(p, n)| folder(p, n)).collect();
            }
            ViewCoverage::Nothing => dto.kind = ViewCoverageKind::Nothing,
        }
        dto
    }
}

/// A fresh id (UUID v4 string) for a new chart group. Ids are made here
/// because the Dart side has no uuid dependency.
#[frb(sync)]
pub fn new_chart_group_id() -> String {
    Uuid::new_v4().to_string()
}

/// How the engine starts the plugin host: the program at `plugin_host` on
/// Linux, the isolated service through the Kotlin shim on Android. `None`:
/// no host, plugins off.
fn plugin_launcher(
    plugin_host: Option<String>,
) -> Option<Arc<dyn dhruva_engine::plugins::HostLauncher>> {
    let exe = plugin_host?;
    #[cfg(target_os = "android")]
    {
        let _ = exe;
        Some(Arc::new(crate::android_launcher::AndroidLauncher::new()))
    }
    #[cfg(not(target_os = "android"))]
    {
        Some(Arc::new(dhruva_engine::plugins::ProcessLauncher::new(
            PathBuf::from(exe),
        )))
    }
}

// Chart import (issue #81).

/// One file the picker found, below the picked folder.
///
/// `size` is signed because a provider may not know it (Kotlin sends -1).
/// A plan with any `size < 0` is refused whole, before anything starts,
/// as `ImportBadFile` with the message `Size unknown: ` and the entry's `rel_path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceEntryDto {
    /// `/`-separated path below the picked folder.
    pub rel_path: String,
    pub size: i64,
    /// Modification time, ms since the Unix epoch.
    pub modified_ms: i64,
    /// The provider's document URI of the file; the import service opens
    /// it from this.
    pub doc_uri: String,
}

/// Convert picker entries, refusing the lot if any size is unknown.
fn source_entries(entries: Vec<SourceEntryDto>) -> Result<Vec<SourceEntry>, BridgeError> {
    entries
        .into_iter()
        .map(|e| {
            let size = u64::try_from(e.size).map_err(|_| BridgeError {
                kind: BridgeErrorKind::ImportBadFile,
                message: format!("Size unknown: {}", e.rel_path),
            })?;
            Ok(SourceEntry {
                rel_path: e.rel_path,
                size,
                modified_ms: e.modified_ms,
                doc: e.doc_uri,
            })
        })
        .collect()
}

impl From<SourceEntry> for SourceEntryDto {
    fn from(e: SourceEntry) -> Self {
        SourceEntryDto {
            rel_path: e.rel_path,
            size: i64::try_from(e.size).unwrap_or(i64::MAX),
            modified_ms: e.modified_ms,
            doc_uri: e.doc,
        }
    }
}

/// What an import gave, for its end page (see `Engine::import_report`).
pub struct ImportReportDto {
    /// Charts this import added or changed.
    pub charts: u32,
    /// Imported files that can't be read.
    pub unreadable: u32,
    /// The file name of the first of them.
    pub first_unreadable: Option<String>,
    /// Imported charts their maker has withdrawn.
    pub cancelled: u32,
}

/// What an import will do; nothing is written yet.
#[derive(Debug, Clone)]
pub struct ImportPlanDto {
    pub id: String,
    /// The folder the set will be in.
    pub dest: String,
    /// Files to copy, in the order `import_file` takes them by index. A
    /// file's `rel_path` may differ from the one given (two picked files
    /// with one name: see `sources`).
    pub files: Vec<SourceEntryDto>,
    /// For each of `files`, its index in the entries the plan was made
    /// from: open that picked file for it.
    pub sources: Vec<u32>,
    /// Files left alone (unchanged since the last import).
    pub skipped: u32,
    /// Bytes still to copy (a resumed import leaves out what is done).
    pub bytes: u64,
    /// Bytes of all of `files`, done or not.
    pub total_bytes: u64,
    /// How many of `files` are done already (a resumed import).
    pub done_files: u32,
    pub free_bytes: u64,
    /// 0 if it fits; else how many bytes must be freed (size plus the
    /// safety margin, less the free space).
    pub needs_bytes: u64,
    pub fits: bool,
    /// `dest` already holds an import from this source.
    pub update: bool,
}

impl From<ImportPlan> for ImportPlanDto {
    fn from(p: ImportPlan) -> Self {
        let needs_bytes = if p.fits {
            0
        } else {
            p.bytes
                .saturating_add(margin_bytes(p.bytes))
                .saturating_sub(p.free_bytes)
        };
        let done_files = u32::try_from(p.done.iter().filter(|d| **d).count()).unwrap_or(u32::MAX);
        ImportPlanDto {
            id: p.id,
            dest: p.dest.to_string_lossy().into_owned(),
            files: p.copy.into_iter().map(Into::into).collect(),
            sources: p
                .sources
                .into_iter()
                .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
                .collect(),
            skipped: u32::try_from(p.skipped).unwrap_or(u32::MAX),
            bytes: p.bytes,
            total_bytes: p.total_bytes,
            done_files,
            free_bytes: p.free_bytes,
            needs_bytes,
            fits: p.fits,
            update: p.update,
        }
    }
}

/// The import that is running now or waits to resume. One at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportStateDto {
    pub id: String,
    /// The set's folder name.
    pub name: String,
    /// `true` while it copies; `false` when it stopped and can resume.
    pub running: bool,
    /// Counts include what was copied before a resume.
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: u32,
    pub files_total: u32,
    /// The picked folder's URI, as kept in the import's journal.
    pub source: String,
    /// The set already exists and is being updated.
    pub update: bool,
}

impl ImportStateDto {
    /// `plan` is the running job's (source, update); a stopped import
    /// carries both itself.
    fn from_state(s: ImportState, plan: Option<(String, bool)>) -> Self {
        let n = |v: usize| u32::try_from(v).unwrap_or(u32::MAX);
        let name = |p: &std::path::Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        match s {
            ImportState::Running { id, dest, snapshot } => {
                let (source, update) = plan.unwrap_or_default();
                ImportStateDto {
                    id,
                    name: name(&dest),
                    running: true,
                    bytes_done: snapshot.bytes_done.min(snapshot.bytes_total),
                    bytes_total: snapshot.bytes_total,
                    files_done: n(snapshot.files_done),
                    files_total: n(snapshot.files_total),
                    source,
                    update,
                }
            }
            ImportState::Stopped(s) => ImportStateDto {
                id: s.id,
                name: name(&s.dest),
                running: false,
                bytes_done: s.done_bytes,
                bytes_total: s.total_bytes,
                files_done: n(s.files_done),
                files_total: n(s.files),
                source: s.source,
                update: s.update,
            },
        }
    }
}

/// One imported or copied chart set in a library folder.
#[derive(Debug, Clone)]
pub struct LibrarySetDto {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    /// The picked folder it was imported from; `None` for a USB copy.
    pub source: Option<String>,
}

// Chart downloads.

/// What kind of charts a source gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceFormatDto {
    Kap,
    Mbtiles,
    S57,
    Shapefile,
    Pmtiles,
}

impl From<Format> for SourceFormatDto {
    fn from(f: Format) -> Self {
        match f {
            Format::Kap => SourceFormatDto::Kap,
            Format::Mbtiles => SourceFormatDto::Mbtiles,
            Format::S57 => SourceFormatDto::S57,
            Format::Shapefile => SourceFormatDto::Shapefile,
            Format::Pmtiles => SourceFormatDto::Pmtiles,
        }
    }
}

/// A pack's area in degrees. `west_deg > east_deg` means it crosses 180°.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackBoxDto {
    pub west_deg: f64,
    pub south_deg: f64,
    pub east_deg: f64,
    pub north_deg: f64,
}

/// A place found by "Search a place".
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceDto {
    pub name: String,
    /// "Rhode Island, United States" for a town, the country for a region,
    /// "" for waters and countries.
    pub within: String,
    /// Its area; a town's is a point.
    pub area: PackBoxDto,
}

impl From<Place> for PlaceDto {
    fn from(p: Place) -> Self {
        PlaceDto {
            name: p.name,
            within: p.within,
            area: PackBoxDto {
                west_deg: p.west_deg,
                south_deg: p.south_deg,
                east_deg: p.east_deg,
                north_deg: p.north_deg,
            },
        }
    }
}

/// One downloadable pack of a source.
#[derive(Debug, Clone, PartialEq)]
pub struct PackDto {
    pub id: String,
    pub name: String,
    /// Download size from the list (the size check has the server's).
    pub bytes: u64,
    pub unpacked_bytes: u64,
    pub edition: Option<String>,
    pub bbox: Option<PackBoxDto>,
    /// The box was drawn by hand, not read from the chart files.
    pub bbox_approx: bool,
    /// Groups the KAP and MBTiles packs of one region.
    pub region: Option<String>,
    /// What kind of pack, for the list ("state pack").
    pub kind: Option<String>,
}

impl From<Pack> for PackDto {
    fn from(p: Pack) -> Self {
        let name = p.shown_name().to_string();
        PackDto {
            id: p.id,
            name,
            bytes: p.bytes,
            unpacked_bytes: p.unpacked_bytes,
            edition: p.edition,
            bbox: p.bbox_deg.map(|[w, s, e, n]| PackBoxDto {
                west_deg: w,
                south_deg: s,
                east_deg: e,
                north_deg: n,
            }),
            bbox_approx: p.bbox_approx,
            region: p.region,
            kind: p.kind,
        }
    }
}

/// One chart source from the source list.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceDto {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub home: String,
    pub format: SourceFormatDto,
    pub official: bool,
    pub planning_only: bool,
    pub licence: String,
    pub licence_url: String,
    pub attribution: Option<String>,
    /// Shown as a quote on the Download screen.
    pub warning: Option<String>,
    /// Its charts need a reader Dhruva does not have yet.
    pub needs_reader: bool,
    pub packs: Vec<PackDto>,
    /// The day the source list in use was made (`YYYY-MM-DD`), the same
    /// for every source of it.
    pub list_date: Option<String>,
}

impl From<Source> for SourceDto {
    fn from(s: Source) -> Self {
        SourceDto {
            id: s.id,
            name: s.name,
            publisher: s.publisher,
            home: s.home,
            format: s.format.into(),
            official: s.official,
            planning_only: s.planning_only,
            licence: s.licence,
            licence_url: s.licence_url,
            attribution: s.attribution,
            warning: s.warning,
            needs_reader: s.needs_reader,
            packs: s.packs.into_iter().map(Into::into).collect(),
            list_date: None,
        }
    }
}

/// The sources of a list, each with the list's date.
fn sources_dto(list: SourceList) -> Vec<SourceDto> {
    list.sources
        .into_iter()
        .map(|s| SourceDto {
            list_date: list.as_of.clone(),
            ..s.into()
        })
        .collect()
}

/// The size check before a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackCheckDto {
    /// Download size, from the server.
    pub length: u64,
    pub unpacked_bytes: u64,
    /// Free bytes on the Charts folder's volume.
    pub free_bytes: u64,
    /// Bytes left to download + unpacked bytes + margin.
    pub need_bytes: u64,
    pub fits: bool,
    /// The folder the pack goes into, below the Charts folder.
    pub dest_name: String,
    /// `dest_name` when that folder exists already.
    pub replaces: Option<String>,
}

impl From<PackCheck> for PackCheckDto {
    fn from(c: PackCheck) -> Self {
        PackCheckDto {
            length: c.length,
            unpacked_bytes: c.unpacked_bytes,
            free_bytes: c.free_bytes,
            need_bytes: c.need_bytes,
            fits: c.fits,
            dest_name: c.dest_name,
            replaces: c.replaces,
        }
    }
}

/// Where a download job is. `Paused` comes with `pause_why`, `Failed`
/// with `failed_why`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobPhaseDto {
    Queued,
    Downloading,
    Unpacking,
    Committing,
    Paused,
    Done,
    Failed,
}

/// Why a download job is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseWhyDto {
    /// The user tapped Pause.
    User,
    /// The connection was lost.
    NoInternet,
    /// The server stopped answering (a time limit ran out).
    NoAnswer,
    /// The network became metered.
    Metered,
    /// The file changed on the server; Resume starts again from zero.
    Changed,
    /// The app was restarted; a job never resumes on its own.
    Restarted,
    TimedOut,
    /// Not enough free space; the archive is kept and Resume unpacks it.
    NoRoom,
    /// Android refused to keep the app running in the background.
    ServiceRefused,
}

impl From<PauseWhy> for PauseWhyDto {
    fn from(w: PauseWhy) -> Self {
        match w {
            PauseWhy::User => PauseWhyDto::User,
            PauseWhy::NoInternet => PauseWhyDto::NoInternet,
            PauseWhy::NoAnswer => PauseWhyDto::NoAnswer,
            PauseWhy::Metered => PauseWhyDto::Metered,
            PauseWhy::Changed => PauseWhyDto::Changed,
            PauseWhy::Restarted => PauseWhyDto::Restarted,
            PauseWhy::TimedOut => PauseWhyDto::TimedOut,
            PauseWhy::NoRoom => PauseWhyDto::NoRoom,
            PauseWhy::ServiceRefused => PauseWhyDto::ServiceRefused,
        }
    }
}

/// One job in Downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadJobDto {
    pub id: String,
    pub source_id: String,
    pub pack_id: String,
    /// The pack's folder name, e.g. "OpenSeaMap Baltic".
    pub name: String,
    pub phase: JobPhaseDto,
    /// Set when `phase` is Paused.
    pub pause_why: Option<PauseWhyDto>,
    /// Set when `phase` is Failed: why, in plain words.
    pub failed_why: Option<String>,
    /// The technical reason of a failure, apart from `failed_why`.
    pub failed_detail: Option<String>,
    pub done_bytes: u64,
    pub total_bytes: u64,
    /// What the pack added; set when `phase` is Done in this run.
    pub counts: Option<DoneCountsDto>,
    /// Set when the job is paused for room: what it needs and the free
    /// space at the pause.
    pub no_room: Option<NoRoomDto>,
    /// It replaces an installed edition: it never uses mobile data.
    pub is_update: bool,
    /// The archive is whole and checked: Resume only unpacks, with no
    /// network. The engine decides; the app never works it out.
    pub only_unpack_left: bool,
    /// The user cancelled it but the engine kept it, failed, so it must
    /// still be shown. False for a cancelled job that was dropped. The app
    /// reads this flag, never the failure text.
    pub kept_after_cancel: bool,
    /// Queued and held until the first chart scan after start ends (a job
    /// from an earlier run): "Waiting for the chart scan", not "in line".
    pub waiting_for_scan: bool,
}

/// How much room a job paused for space needs: bytes left to download,
/// plus the kept unpacked bytes, plus the margin; and the free space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoRoomDto {
    pub need_bytes: u64,
    pub free_bytes: u64,
}

/// What a finished pack put in the Charts folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoneCountsDto {
    /// Charts found in the pack's folder.
    pub added: u64,
    /// Files in the archive that are not chart files.
    pub skipped: u64,
    /// The names of the cells their producer has cancelled: left out, and
    /// in neither count above.
    pub cancelled: Vec<String>,
    /// Files the scan could not read.
    pub unreadable: u64,
    /// The first of those, as `file: why`.
    pub unreadable_files: Vec<String>,
    /// Bytes of the pack on this device.
    pub bytes: u64,
}

impl From<DoneCounts> for DoneCountsDto {
    fn from(c: DoneCounts) -> Self {
        DoneCountsDto {
            added: c.added,
            skipped: c.skipped,
            cancelled: c.cancelled,
            unreadable: c.unreadable,
            unreadable_files: c.unreadable_files,
            bytes: c.bytes,
        }
    }
}

impl From<DownloadJob> for DownloadJobDto {
    fn from(j: DownloadJob) -> Self {
        let (phase, pause_why, failed_why) = match j.phase {
            JobPhase::Queued => (JobPhaseDto::Queued, None, None),
            JobPhase::Downloading => (JobPhaseDto::Downloading, None, None),
            JobPhase::Unpacking => (JobPhaseDto::Unpacking, None, None),
            JobPhase::Committing => (JobPhaseDto::Committing, None, None),
            JobPhase::Paused(w) => (JobPhaseDto::Paused, Some(w.into()), None),
            JobPhase::Done => (JobPhaseDto::Done, None, None),
            JobPhase::Failed(m) => (JobPhaseDto::Failed, None, Some(m)),
        };
        DownloadJobDto {
            id: j.id,
            source_id: j.source_id,
            pack_id: j.pack_id,
            name: j.name,
            phase,
            pause_why,
            failed_why,
            failed_detail: j.failed_detail,
            done_bytes: j.done_bytes,
            total_bytes: j.total_bytes,
            counts: j.counts.map(Into::into),
            no_room: j.no_room.map(|r| NoRoomDto {
                need_bytes: r.need_bytes,
                free_bytes: r.free_bytes,
            }),
            is_update: j.is_update,
            only_unpack_left: j.only_unpack_left,
            kept_after_cancel: j.kept_after_cancel,
            waiting_for_scan: j.waiting_for_scan,
        }
    }
}

/// A pack folder in the Charts folder that a download made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledPackDto {
    pub folder: String,
    pub source_id: String,
    pub pack_id: String,
    pub edition: Option<String>,
    pub attribution: Option<String>,
    pub licence: String,
}

impl From<InstalledPack> for InstalledPackDto {
    fn from(p: InstalledPack) -> Self {
        InstalledPackDto {
            folder: p.folder.to_string_lossy().into_owned(),
            source_id: p.source_id,
            pack_id: p.pack_id,
            edition: p.edition,
            attribution: p.attribution,
            licence: p.licence,
        }
    }
}

/// What "Check for updates" found for one installed pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackUpdateDto {
    pub pack: InstalledPackDto,
    /// The server's file differs from the one installed.
    pub newer: bool,
    /// The server's file size (0 when `error` is set).
    pub length: u64,
    /// Why this pack could not be checked ("Not listed", or the server or
    /// network error).
    pub error: Option<String>,
}

impl From<PackUpdate> for PackUpdateDto {
    fn from(u: PackUpdate) -> Self {
        PackUpdateDto {
            pack: u.pack.into(),
            newer: u.newer,
            length: u.length,
            error: u.error,
        }
    }
}

/// Places "Search a place" shows at most.
const MAX_PLACES: usize = 6;

// The engine.

#[frb(opaque)]
pub struct DhruvaEngine {
    /// Shared with the plugin tile pool's threads while they work.
    engine: Arc<Engine>,
    data_dir: PathBuf,
    tiles: PluginTilePool,
    /// Packages waiting for `plugin_install`, by offer token.
    staged: std::sync::Mutex<std::collections::HashMap<i64, PathBuf>>,
}

impl DhruvaEngine {
    /// Open the engine with its database in `data_dir`. `chart_dirs` is used
    /// until the user saves chart folders with `set_chart_dirs`.
    /// `storage_limited` is true when the platform limits what the app may
    /// read (Android before all-files access). `library_dirs` are the app's
    /// own Charts folders, where imports go. `plugin_host` is the
    /// plugin-host program to start for plugins; `None` turns plugins off
    /// ("Plugin host not found"). On Android the host is an isolated service
    /// the app starts itself: any `Some` turns plugins on there.
    pub fn open(
        data_dir: String,
        chart_dirs: Vec<String>,
        storage_limited: bool,
        library_dirs: Vec<String>,
        plugin_host: Option<String>,
    ) -> Result<DhruvaEngine, BridgeError> {
        let data_dir = PathBuf::from(data_dir);
        let mut cfg = EngineConfig::new(
            data_dir.clone(),
            chart_dirs.into_iter().map(PathBuf::from).collect(),
        );
        cfg.storage_limited = storage_limited;
        cfg.library_dirs = library_dirs.into_iter().map(PathBuf::from).collect();
        cfg.plugin_launcher = plugin_launcher(plugin_host);
        // Packages staged by an earlier run are of no use: their offers
        // died with that run.
        let _ = std::fs::remove_dir_all(data_dir.join(PLUGIN_STAGING));
        Ok(DhruvaEngine {
            engine: Arc::new(Engine::open(cfg)?),
            data_dir,
            tiles: PluginTilePool::new(),
            staged: Default::default(),
        })
    }

    /// Test hook for the end-to-end tests on an emulator
    /// (`app/integration_test/e2e_test.dart`); the app never calls it.
    /// Like `open`, but `sources_json` replaces the chart source list and
    /// downloads may also use `http://127.0.0.1` and `http://localhost`,
    /// where the test serves a small pack. The list is read as it is, with
    /// no https check. `first_scan_hold_s` holds the first chart scan that
    /// long, after the saved chart list and the base map show, as a large
    /// chart set's scan takes on a phone (#102).
    #[doc(hidden)]
    pub fn open_for_e2e_tests(
        data_dir: String,
        chart_dirs: Vec<String>,
        storage_limited: bool,
        library_dirs: Vec<String>,
        plugin_host: Option<String>,
        sources_json: String,
        first_scan_hold_s: u32,
    ) -> Result<DhruvaEngine, BridgeError> {
        let list: dhruva_download::sources::SourceList = serde_json::from_str(&sources_json)
            .map_err(|e| BridgeError {
                kind: BridgeErrorKind::InvalidInput,
                message: format!("Bad test source list: {e}"),
            })?;
        let data_dir = PathBuf::from(data_dir);
        let mut cfg = EngineConfig::new(
            data_dir.clone(),
            chart_dirs.into_iter().map(PathBuf::from).collect(),
        );
        cfg.storage_limited = storage_limited;
        cfg.library_dirs = library_dirs.into_iter().map(PathBuf::from).collect();
        cfg.plugin_launcher = plugin_launcher(plugin_host);
        // As in `open`: packages staged by an earlier run are of no use.
        let _ = std::fs::remove_dir_all(data_dir.join(PLUGIN_STAGING));
        cfg.download_http_for_tests = true;
        let hold = std::time::Duration::from_secs(first_scan_hold_s.into());
        let hooks = dhruva_engine::engine::OpenHooks {
            before_chart_scan: (!hold.is_zero())
                .then(|| std::sync::Arc::new(move || std::thread::sleep(hold)) as _),
            ..Default::default()
        };
        let engine = Engine::open_with_hooks(cfg, hooks)?;
        engine.set_chart_sources_for_tests(Some(list));
        Ok(DhruvaEngine {
            engine: Arc::new(engine),
            data_dir,
            tiles: PluginTilePool::new(),
            staged: Default::default(),
        })
    }

    /// Forward every engine event to `sink` until the engine or the Dart
    /// stream goes away. Fails if the forwarding thread cannot start (then
    /// no event would ever arrive: the anchor watch is unmonitored).
    #[frb(sync)]
    pub fn events(&self, sink: StreamSink<EngineEventDto>) -> Result<(), BridgeError> {
        forward_events(
            std::thread::Builder::new().name("dhruva-events".into()),
            self.engine.subscribe(),
            move |ev| sink.add(ev).is_ok(),
        )
    }

    // Charts.

    /// One chart tile; see `TileDto::complete`.
    pub fn render_tile(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourModeDto,
    ) -> Result<TileDto, BridgeError> {
        Ok(self.engine.render_tile_full(z, x, y, mode.into())?.into())
    }

    /// PNG of the `type=overlay` packs for one tile, or null when none
    /// covers it. Async, like `render_tile`.
    pub fn render_overlay_tile(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourModeDto,
    ) -> Result<Option<TileDto>, BridgeError> {
        Ok(tile_dto(self.engine.render_overlay_tile_full(
            z,
            x,
            y,
            mode.into(),
        )?))
    }

    /// Whether any `type=overlay` pack is selected.
    #[frb(sync)]
    pub fn overlay_packs_on(&self) -> bool {
        self.engine.overlay_packs_on()
    }

    /// The encoded draw list of one tile, or null when no vector chart is
    /// drawn there. Async (ruling R24): a cache miss builds the list, and
    /// may load a cell from disk, on the bridge's worker thread, never on
    /// the UI thread. A cache hit costs only the copy to Dart.
    pub fn vector_tile(
        &self,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
    ) -> Result<Option<Vec<u8>>, BridgeError> {
        // The bridge needs the bytes by value: one copy of the cached list.
        Ok(self
            .engine
            .vector_tile(z, x, y, px_per_mm)?
            .map(|b| b.as_ref().clone()))
    }

    /// The chart folders in the order they draw, top first.
    #[frb(sync)]
    pub fn chart_folder_order(&self) -> Vec<String> {
        self.engine
            .chart_folder_order()
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    /// Save a new folder order: `folders` is the moved list, the folders the
    /// sheet shows, in their new order. A folder with no chart is
    /// invalidInput and nothing changes.
    pub fn set_chart_folder_order(&self, folders: Vec<String>) -> Result<(), BridgeError> {
        let v: Vec<PathBuf> = folders.into_iter().map(PathBuf::from).collect();
        Ok(self.engine.set_chart_folder_order(&v)?)
    }

    /// The bands of the chart stack, top first. Band `n` is the `band`
    /// argument of the two tile calls below.
    #[frb(sync)]
    pub fn chart_bands(&self) -> Vec<ChartBandDto> {
        self.engine
            .chart_bands()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// PNG of one raster band for one tile, or null when it draws nothing
    /// there. Async, like `render_tile`. A band out of range is invalidInput.
    pub fn render_band_tile(
        &self,
        band: u32,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourModeDto,
    ) -> Result<Option<TileDto>, BridgeError> {
        Ok(tile_dto(self.engine.render_band_tile_full(
            band,
            z,
            x,
            y,
            mode.into(),
        )?))
    }

    /// The draw list of one vector band for one tile, or null when it draws
    /// nothing there. Async, like `vector_tile`. A band out of range is
    /// invalidInput.
    pub fn vector_band_tile(
        &self,
        band: u32,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
    ) -> Result<Option<Vec<u8>>, BridgeError> {
        // One copy of the cached list, as `vector_tile`.
        Ok(self
            .engine
            .vector_band_tile(band, z, x, y, px_per_mm)?
            .map(|b| b.as_ref().clone()))
    }

    /// The vector chart objects drawn at (`lat`, `lon`): points and lines
    /// within `radius_px` (pixels at map zoom `zoom`), areas holding it,
    /// with decoded attributes. Async, like `vector_tile`: it may load a
    /// cell from disk.
    pub fn objects_at(
        &self,
        lat: f64,
        lon: f64,
        zoom: f64,
        radius_px: f32,
        px_per_mm: f32,
    ) -> Result<ObjectsAtDto, BridgeError> {
        Ok(self
            .engine
            .objects_at(LatLon { lat, lon }, zoom, radius_px, px_per_mm)?
            .into())
    }

    /// The S-52 colour table of `mode`, 4 bytes (R, G, B, A) per colour id.
    #[frb(sync)]
    pub fn s52_colours(&self, mode: ColourModeDto) -> Vec<u8> {
        self.engine
            .s52_colours(mode.into())
            .into_iter()
            .flatten()
            .collect()
    }

    /// The colour ids (indexes into [`Self::s52_colours`], in fours) of
    /// water shallower than the safety depth.
    #[frb(sync)]
    pub fn s52_shallow_colours(&self) -> Vec<u16> {
        dhruva_s52::Library::builtin().shallow_colour_ids()
    }

    /// The S-52 symbol atlas of `mode`, as PNG bytes.
    #[frb(sync)]
    pub fn s52_atlas(&self, mode: ColourModeDto) -> Vec<u8> {
        self.engine.s52_atlas(mode.into())
    }

    /// Every S-52 symbol, indexed by id.
    #[frb(sync)]
    pub fn s52_symbols(&self) -> Vec<S52SymbolDto> {
        self.engine
            .s52_symbols()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[frb(sync)]
    pub fn s52_settings(&self) -> S52SettingsDto {
        self.engine.s52_settings().into()
    }

    /// Why the S-52 settings saved before the last shutdown could not be
    /// read (the defaults are in use until the user saves). Show it.
    #[frb(sync)]
    pub fn s52_restore_error(&self) -> Option<String> {
        self.engine.s52_restore_error()
    }

    /// Depths out of order, below 0, above 1000 m or not finite are
    /// invalidInput and change nothing.
    pub fn set_s52_settings(&self, s: S52SettingsDto) -> Result<(), BridgeError> {
        Ok(self.engine.set_s52_settings(s.into())?)
    }

    /// As set_s52_settings, from the user's "Save depths": the depths
    /// count as confirmed even when unchanged, clearing a restore error.
    pub fn save_s52_depths(&self, s: S52SettingsDto) -> Result<(), BridgeError> {
        Ok(self.engine.save_s52_depths(s.into())?)
    }

    /// PNG bytes of one tile with its vector charts painted over the
    /// raster charts (the headless image path).
    pub fn render_tile_with_vectors(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: ColourModeDto,
        px_per_mm: f32,
    ) -> Result<Vec<u8>, BridgeError> {
        Ok(self
            .engine
            .render_tile_with_vectors(z, x, y, mode.into(), px_per_mm)?)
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

    /// The platform's Charts folders now (an SD card put in or taken out).
    /// Returns whether the list changed. With `rescan` the charts are
    /// scanned again here; otherwise the caller rescans right after.
    pub fn set_library_dirs(&self, dirs: Vec<String>, rescan: bool) -> bool {
        self.engine
            .set_library_dirs(dirs.into_iter().map(PathBuf::from).collect(), rescan)
    }

    /// Open every chart again and save a new chart list.
    pub fn rebuild_chart_list(&self) -> Vec<ChartErrorDto> {
        chart_errors(self.engine.rebuild_chart_list())
    }

    #[frb(sync)]
    pub fn charts(&self) -> Vec<ChartInfoDto> {
        self.engine
            .charts()
            .into_iter()
            .map(|c| {
                let adjusted =
                    adjusted_areas_of(c.kind, || self.engine.cm93_adjusted_areas(&c.path));
                let mut d = ChartInfoDto::from(c);
                d.adjusted_areas = adjusted;
                d
            })
            .collect()
    }

    /// The outline of the CM93 area `key` with the offset (`east_m`,
    /// `north_m`) applied; null when the area is not known. Async: it may
    /// load a cell.
    pub fn cm93_area_outline(
        &self,
        key: String,
        east_m: f64,
        north_m: f64,
    ) -> Option<Vec<LatLonDto>> {
        self.engine
            .cm93_area_outline(&key, east_m, north_m)
            .map(|v| v.into_iter().map(Into::into).collect())
    }

    /// Saves the offset of the CM93 area `key`, ground metres.
    pub fn set_cm93_offset(
        &self,
        key: String,
        east_m: f64,
        north_m: f64,
    ) -> Result<(), BridgeError> {
        Ok(self.engine.set_cm93_offset(&key, east_m, north_m)?)
    }

    #[frb(sync)]
    pub fn chart_errors(&self) -> Vec<ChartErrorDto> {
        chart_errors(self.engine.chart_errors())
    }

    // Chart groups and quilt settings.

    pub fn list_chart_groups(&self) -> Result<Vec<ChartGroupDto>, BridgeError> {
        Ok(self
            .engine
            .list_chart_groups()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Insert or update by id. A blank or duplicate name is InvalidInput.
    pub fn save_chart_group(&self, g: ChartGroupDto) -> Result<(), BridgeError> {
        Ok(self.engine.save_chart_group(&g.into())?)
    }

    pub fn delete_chart_group(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.delete_chart_group(&id)?)
    }

    #[frb(sync)]
    pub fn active_chart_group(&self) -> Option<String> {
        self.engine.active_chart_group()
    }

    /// `None` is all charts; an unknown id is InvalidInput.
    pub fn set_active_chart_group(&self, id: Option<String>) -> Result<(), BridgeError> {
        Ok(self.engine.set_active_chart_group(id.as_deref())?)
    }

    /// One automatic group per chart folder (empty with the switch off).
    #[frb(sync)]
    pub fn list_auto_chart_groups(&self) -> Vec<ChartGroupDto> {
        self.engine
            .list_auto_chart_groups()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    #[frb(sync)]
    pub fn auto_chart_groups_on(&self) -> bool {
        self.engine.auto_chart_groups_on()
    }

    pub fn set_auto_chart_groups_on(&self, on: bool) -> Result<(), BridgeError> {
        Ok(self.engine.set_auto_chart_groups_on(on)?)
    }

    /// Save a hand-made copy of an automatic group. An unknown id is
    /// InvalidInput.
    pub fn copy_auto_chart_group(&self, id: String) -> Result<ChartGroupDto, BridgeError> {
        Ok(self.engine.copy_auto_chart_group(&id)?.into())
    }

    /// Why the active automatic group was dropped, once.
    #[frb(sync)]
    pub fn take_group_notice(&self) -> Option<GroupNoticeDto> {
        self.engine.take_group_notice().map(Into::into)
    }

    /// What clearing the old chart settings has to say, one at a time,
    /// each once.
    #[frb(sync)]
    pub fn take_chart_notice(&self) -> Option<ChartNoticeDto> {
        self.engine.take_chart_notice().map(|n| match n {
            ChartNotice::OrderCleared => ChartNoticeDto::OrderCleared,
            ChartNotice::GroupCleared => ChartNoticeDto::GroupCleared,
        })
    }

    /// Switch a chart on or off, saved.
    /// Not sync: it writes the data file.
    pub fn set_chart_on(&self, path: String, on: bool) -> Result<(), BridgeError> {
        Ok(self.engine.set_chart_on(std::path::Path::new(&path), on)?)
    }

    /// Switch every chart in a folder on or off, saved.
    pub fn set_folder_on(&self, folder: String, on: bool) -> Result<(), BridgeError> {
        Ok(self
            .engine
            .set_folder_on(std::path::Path::new(&folder), on)?)
    }

    /// Name a chart folder, saved; a blank name goes back to its own.
    pub fn rename_chart_folder(&self, folder: String, name: String) -> Result<(), BridgeError> {
        Ok(self
            .engine
            .rename_chart_folder(std::path::Path::new(&folder), &name)?)
    }

    /// The name shown for a chart folder: the given one, or its own.
    #[frb(sync)]
    pub fn chart_folder_name(&self, folder: String) -> String {
        self.engine.chart_folder_name(std::path::Path::new(&folder))
    }

    #[frb(sync)]
    pub fn any_chart_switched(&self) -> bool {
        self.engine.any_chart_switched()
    }

    /// Every chart touching the view, top drawn first, a folder's charts
    /// together.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn charts_here(
        &self,
        lat: f64,
        lon: f64,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        z: u8,
    ) -> Vec<ChartHereDto> {
        self.engine
            .charts_here(view_area(lat, lon, south, west, north, east, z))
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The place of each chart of `folder` that has one, by the chart's
    /// path. Not sync: looking places up takes a moment.
    pub fn chart_places(&self, folder: String) -> HashMap<String, String> {
        self.engine
            .chart_places(Path::new(&folder))
            .into_iter()
            .map(|(p, place)| (p.to_string_lossy().into_owned(), place))
            .collect()
    }

    /// The charts drawn but seen nowhere in the view, each with the folder
    /// that covers most of it. Not sync: it may decode tiles.
    #[allow(clippy::too_many_arguments)]
    pub fn charts_under(
        &self,
        lat: f64,
        lon: f64,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        z: u8,
    ) -> HashMap<String, String> {
        let text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
        self.engine
            .charts_under(view_area(lat, lon, south, west, north, east, z))
            .into_iter()
            .map(|(chart, folder)| (text(chart), text(folder)))
            .collect()
    }

    #[frb(sync)]
    pub fn chart_detail(&self) -> i8 {
        self.engine.chart_detail()
    }

    /// Outside -5..=5 is InvalidInput.
    pub fn set_chart_detail(&self, d: i8) -> Result<(), BridgeError> {
        Ok(self.engine.set_chart_detail(d)?)
    }

    /// The charts switched off, those hidden in Settings aside.
    #[frb(sync)]
    pub fn switched_off_charts(&self) -> Vec<String> {
        self.engine
            .switched_off_charts()
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    #[frb(sync)]
    pub fn hidden_charts(&self) -> Vec<String> {
        self.engine
            .hidden_charts()
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }

    pub fn set_chart_hidden(&self, path: String, hidden: bool) -> Result<(), BridgeError> {
        Ok(self
            .engine
            .set_chart_hidden(std::path::Path::new(&path), hidden)?)
    }

    /// Whether the group (all charts for `None`) has a visible chart
    /// covering the point; an unknown id covers nothing.
    pub fn group_covers(&self, id: Option<String>, lat: f64, lon: f64) -> bool {
        self.engine.group_covers(id.as_deref(), LatLon { lat, lon })
    }

    /// Why the map may show no chart in the view (at its centre and tile
    /// zoom `z`), in the active group.
    #[allow(clippy::too_many_arguments)]
    pub fn view_coverage(
        &self,
        lat: f64,
        lon: f64,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        z: u8,
    ) -> ViewCoverageDto {
        self.engine
            .view_coverage(view_area(lat, lon, south, west, north, east, z))
            .into()
    }

    /// Where to look instead when none of `folder`'s charts would draw in
    /// `area` at tile zoom `z`; `None` to stay.
    pub fn pack_view(&self, folder: String, area: PackBoxDto, z: u8) -> Option<PackViewDto> {
        let area = dhruva_core::Bounds {
            south: area.south_deg,
            west: area.west_deg,
            north: area.north_deg,
            east: area.east_deg,
        };
        self.engine
            .pack_view(std::path::Path::new(&folder), area, z)
            .map(|(at, zoom)| PackViewDto {
                lat: at.lat,
                lon: at.lon,
                zoom,
            })
    }

    /// See [`Engine::chart_card`].
    pub fn chart_card(&self, lat: f64, lon: f64, z: u8) -> Option<ChartCardKind> {
        self.engine
            .chart_card(LatLon { lat, lon }, z)
            .map(|c| match c {
                ChartCard::NoCharts => ChartCardKind::NoCharts,
                ChartCard::NoChartHere => ChartCardKind::NoChartHere,
            })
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

    /// Start (`Some`) or stop (`None`) the simulator. `InvalidInput` for a
    /// speed below 0 or not finite, a course outside 0 to 360 degrees, or a
    /// start off the globe.
    #[frb(sync)]
    pub fn set_simulator(&self, cfg: Option<SimConfigDto>) -> Result<(), BridgeError> {
        let cfg = cfg.map(SimConfig::try_from).transpose()?;
        self.engine.set_simulator(cfg);
        Ok(())
    }

    #[frb(sync)]
    pub fn last_fix(&self) -> Option<PositionFixDto> {
        self.engine.last_fix().map(Into::into)
    }

    /// Whether `last_fix` is too old to be where the boat is now.
    #[frb(sync)]
    pub fn position_is_old(&self) -> bool {
        self.engine.position_is_old()
    }

    /// There is no `last_fix` at all though a route is followed or a MOB is
    /// on, for as long as makes a position old.
    #[frb(sync)]
    pub fn position_missing(&self) -> bool {
        self.engine.position_missing()
    }

    /// Which colours to show now. Keeps no state: the app keeps the hand
    /// choice and the saved place from the answer.
    #[frb(sync)]
    pub fn colours_now(&self, ask: ColoursAskDto) -> ColoursNowDto {
        self.engine.colours(&ask.into()).into()
    }

    /// The smoothed speed and course shown with the last fix.
    #[frb(sync)]
    pub fn last_motion(&self) -> MotionDto {
        self.engine.last_motion().into()
    }

    /// The app is on screen (`true`) or not.
    #[frb(sync)]
    pub fn set_app_visible(&self, visible: bool) {
        self.engine.set_app_visible(visible);
    }

    /// What the GPS source should do now.
    #[frb(sync)]
    pub fn gps_request(&self) -> GpsRequestDto {
        self.engine.gps_request().into()
    }

    /// Median seconds between device fixes (`None` until known).
    #[frb(sync)]
    pub fn fix_interval_s(&self) -> Option<f64> {
        self.engine.fix_interval_s()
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

    /// Whether this device may run the anchor watch. False on a phone or
    /// tablet (Android): its own GPS is carried, so it can't be the Boat
    /// GPS, and arming is refused.
    #[frb(sync)]
    pub fn anchor_allowed(&self) -> bool {
        self.engine.anchor_allowed()
    }

    // Magnetic variation.

    #[frb(sync)]
    pub fn variation_at(&self, lat: f64, lon: f64) -> VariationDto {
        self.engine.variation_at(LatLon { lat, lon }).into()
    }

    /// Range and true bearing from `from` to `to`, for read-outs.
    #[frb(sync)]
    pub fn range_bearing(&self, from: LatLonDto, to: LatLonDto) -> RangeBearingDto {
        let (a, b) = (LatLon::from(from), LatLon::from(to));
        RangeBearingDto {
            distance_nm: distance_nm(a, b),
            bearing_deg: bearing_deg(a, b),
        }
    }

    /// A true bearing at a place as a magnetic one, worked out with the
    /// variation there. `None` in the blackout zone (unless the variation is
    /// manual): no magnetic value is shown there.
    #[frb(sync)]
    pub fn magnetic_bearing(&self, lat: f64, lon: f64, true_deg: f64) -> Option<f64> {
        self.engine
            .variation_at(LatLon { lat, lon })
            .to_magnetic(true_deg)
    }

    #[frb(sync)]
    pub fn magnetic_model(&self) -> ModelInfoDto {
        self.engine.magnetic_model().into()
    }

    /// Use a `WMM.COF` the user picked. A bad file is `BadFile`.
    pub fn load_magnetic_model(&self, path: String) -> Result<ModelInfoDto, BridgeError> {
        Ok(self
            .engine
            .load_magnetic_model(&PathBuf::from(path))?
            .into())
    }

    /// Back to the built-in model; deletes the user's file.
    pub fn remove_magnetic_model(&self) -> Result<ModelInfoDto, BridgeError> {
        Ok(self.engine.remove_magnetic_model()?.into())
    }

    /// `None`: automatic (from the model).
    #[frb(sync)]
    pub fn manual_variation(&self) -> Option<f64> {
        match self.engine.variation_source() {
            VariationSource::Auto => None,
            VariationSource::Manual { var_deg } => Some(var_deg),
        }
    }

    /// `Some`: a manual value, east positive, within 180 degrees
    /// (else `InvalidInput`). `None`: automatic.
    pub fn set_manual_variation(&self, var_deg: Option<f64>) -> Result<(), BridgeError> {
        let s = match var_deg {
            None => VariationSource::Auto,
            Some(var_deg) => VariationSource::Manual { var_deg },
        };
        Ok(self.engine.set_variation_source(s)?)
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

    pub fn save_waypoint(&self, w: WaypointDto) -> Result<(), BridgeError> {
        Ok(self.engine.save_waypoint(&w.try_into()?)?)
    }

    /// What the chart draws for the marks in a box (south, west, north, east
    /// in degrees; `west > east` crosses 180°): every mark up to 300, and
    /// above that clusters on a grid of cells `cell_px` wide at `zoom`.
    /// MOB marks are never clustered; the app draws the followed route above
    /// the marks and their clusters.
    /// Async: it reads the file.
    pub fn marks_in_view(
        &self,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        zoom: f64,
        cell_px: f64,
    ) -> Result<MarksInViewDto, BridgeError> {
        let got = self.engine.marks_in_view(&MarkView {
            south,
            west,
            north,
            east,
            zoom,
            cell_px,
        })?;
        Ok(MarksInViewDto {
            items: got
                .items
                .into_iter()
                .map(|i| match i {
                    MarkItem::Mark(w) => MarkItemDto {
                        mark: Some(w.into()),
                        cluster: None,
                    },
                    MarkItem::Cluster {
                        center,
                        count,
                        south,
                        west,
                        north,
                        east,
                    } => MarkItemDto {
                        mark: None,
                        cluster: Some(MarkClusterDto {
                            center: center.into(),
                            count: u32::try_from(count).unwrap_or(u32::MAX),
                            south,
                            west,
                            north,
                            east,
                        }),
                    },
                })
                .collect(),
            total: u32::try_from(got.total).unwrap_or(u32::MAX),
        })
    }

    /// One page of marks, and how many marks match `query` (a
    /// case-insensitive name search) in all. The newest first; with `near`
    /// the nearest first, else with `by_name` by name. Async.
    pub fn list_marks_page(
        &self,
        offset: u32,
        limit: u32,
        query: Option<String>,
        near: Option<LatLonDto>,
        by_name: bool,
    ) -> Result<MarkListDto, BridgeError> {
        let order = match near {
            Some(p) => MarkOrder::Near(p.into()),
            None if by_name => MarkOrder::Name,
            None => MarkOrder::Newest,
        };
        let (marks, total) = self.engine.list_marks_page(
            offset as usize,
            limit as usize,
            query.as_deref(),
            order,
        )?;
        Ok(MarkListDto::new(marks, total))
    }

    pub fn delete_waypoint(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.delete_waypoint(parse_id(&id)?)?)
    }

    pub fn save_route(&self, r: RouteDto) -> Result<(), BridgeError> {
        Ok(self.engine.save_route(&r.try_into()?)?)
    }

    pub fn get_route(&self, id: String) -> Result<RouteDto, BridgeError> {
        Ok(self.engine.get_route(parse_id(&id)?)?.into())
    }

    /// One page of route summaries (no points) and the number of routes.
    /// Async.
    pub fn list_routes_page(&self, offset: u32, limit: u32) -> Result<RouteListDto, BridgeError> {
        let (routes, total) = self
            .engine
            .list_routes_page(offset as usize, limit as usize)?;
        Ok(RouteListDto {
            routes: routes.into_iter().map(Into::into).collect(),
            total: u32::try_from(total).unwrap_or(u32::MAX),
        })
    }

    pub fn delete_route(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.delete_route(parse_id(&id)?)?)
    }

    /// Give a route a new name (trimmed; blank is refused). A followed
    /// route keeps its place. Not sync: it writes to disk.
    pub fn rename_route(&self, id: String, name: String) -> Result<(), BridgeError> {
        Ok(self.engine.rename_route(parse_id(&id)?, &name)?)
    }

    /// A name for a new route, after the marks at its ends, else
    /// `fallback`; with a number if it is taken. Not sync.
    pub fn suggest_route_name(
        &self,
        from: LatLonDto,
        to: LatLonDto,
        fallback: String,
    ) -> Result<String, BridgeError> {
        Ok(self
            .engine
            .suggest_route_name(from.into(), to.into(), &fallback)?)
    }

    pub fn activate_route(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.activate_route(parse_id(&id)?)?)
    }

    // Chart import. None of these is `sync`: they touch the disk, so FRB
    // runs them on its worker threads, never the UI isolate.

    /// Plan importing a picked folder as `<root>/<name>`. `source` is the
    /// folder's URI. Writes nothing.
    pub fn import_plan(
        &self,
        root: String,
        name: String,
        source: String,
        entries: Vec<SourceEntryDto>,
    ) -> Result<ImportPlanDto, BridgeError> {
        let entries = source_entries(entries)?;
        Ok(self
            .engine
            .import_plan(&PathBuf::from(root), &name, &source, entries)?
            .into())
    }

    /// Plan updating the existing set `<root>/<folder>`: only new or
    /// changed files are copied.
    pub fn import_update_plan(
        &self,
        root: String,
        folder: String,
        source: String,
        entries: Vec<SourceEntryDto>,
    ) -> Result<ImportPlanDto, BridgeError> {
        let entries = source_entries(entries)?;
        Ok(self
            .engine
            .import_update_plan(&PathBuf::from(root), &folder, &source, entries)?
            .into())
    }

    /// Plan importing single picked files into the "Imported files" set.
    pub fn import_files_plan(
        &self,
        root: String,
        entries: Vec<SourceEntryDto>,
    ) -> Result<ImportPlanDto, BridgeError> {
        let entries = source_entries(entries)?;
        Ok(self
            .engine
            .import_files_plan(&PathBuf::from(root), entries)?
            .into())
    }

    /// What import `id` gave; `None` unless it is the latest import that
    /// was moved into place.
    #[frb(sync)]
    pub fn import_report(&self, id: String) -> Option<ImportReportDto> {
        let n = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
        self.engine.import_report(&id).map(|r| ImportReportDto {
            charts: n(r.charts),
            unreadable: n(r.unreadable),
            first_unreadable: r.first_unreadable,
            cancelled: n(r.cancelled),
        })
    }

    /// Start the copy of the open plan `id` as a job that outlives the
    /// app's screens. The Android import service (or a test) then takes
    /// its files one by one; this engine sends `ImportProgress` and
    /// `ImportEnded`. On an error the plan stays open.
    pub fn import_start(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.import_start(&id)?)
    }

    /// Ask import `id` to stop and keep what is copied, so it can resume.
    /// It ends with `ImportEnded` (neither `done` nor `cancelled`).
    pub fn import_stop(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.import_stop(&id)?)
    }

    /// Ask the running import `id` to cancel: it ends with `ImportEnded`
    /// (`cancelled`) and its staging folder is deleted.
    pub fn import_cancel(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.import_cancel(&id)?)
    }

    /// The import running now, or the one that stopped and waits to
    /// resume (`running` tells which). `None` when there is none.
    pub fn import_state(&self) -> Option<ImportStateDto> {
        let s = self.engine.import_state()?;
        let plan = match &s {
            ImportState::Running { id, .. } => {
                import_job::get(id).map(|j| (j.plan().source.clone(), j.plan().update))
            }
            ImportState::Stopped(_) => None,
        };
        Some(ImportStateDto::from_state(s, plan))
    }

    /// Plan the rest of the stopped import `id` from a new listing of its
    /// source. Files already copied (same size and time) are `done`; files
    /// the listing no longer has are left out. Start it with
    /// `import_start`.
    pub fn import_resume_plan(
        &self,
        id: String,
        entries: Vec<SourceEntryDto>,
    ) -> Result<ImportPlanDto, BridgeError> {
        let entries = source_entries(entries)?;
        Ok(self.engine.import_resume_plan(&id, entries)?.into())
    }

    /// The files the stopped import `id` was to copy, as its journal
    /// keeps them. Picked files have no folder to list again: the app
    /// checks these on the phone and plans the resume from what is left.
    pub fn import_stopped_entries(&self, id: String) -> Result<Vec<SourceEntryDto>, BridgeError> {
        Ok(self
            .engine
            .import_stopped_entries(&id)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Delete the stopped import `id` and everything it copied. Returns
    /// the bytes freed.
    pub fn import_discard(&self, id: String) -> Result<u64, BridgeError> {
        Ok(self.engine.import_discard(&id)?)
    }

    /// Forget the plan `id` that was never started: nothing was written,
    /// the library is unchanged. A resume plan leaves its stopped import
    /// alone. This never cancels a running import or discards a stopped
    /// one: those end with `import_cancel` and `import_discard`.
    pub fn import_abort(&self, id: String) {
        self.engine.import_abort(&id);
    }

    /// Every chart set in the library folders.
    pub fn library_sets(&self) -> Vec<LibrarySetDto> {
        self.engine
            .library_sets()
            .into_iter()
            .map(|(path, bytes, source)| LibrarySetDto {
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: path.to_string_lossy().into_owned(),
                bytes,
                source,
            })
            .collect()
    }

    /// Delete one set from a library folder. Returns the bytes freed.
    pub fn remove_library_set(&self, path: String) -> Result<u64, BridgeError> {
        Ok(self.engine.remove_library_set(&PathBuf::from(path))?)
    }

    // Chart downloads. Only the calls a person starts touch the network:
    // `refresh_chart_sources`, `check_pack`, `download_pack`,
    // `resume_download` and `check_updates`. None is `sync`.

    /// The chart sources: a newer list saved by "Refresh list", else the
    /// built-in one. No network.
    pub fn chart_sources(&self) -> Vec<SourceDto> {
        sources_dto(self.engine.chart_sources())
    }

    /// At most 6 places for what the user typed, best first, from the list
    /// built into the engine. No network. Words after a comma narrow by
    /// what the place is in ("newport, wales").
    pub fn search_places(&self, query: String) -> Vec<PlaceDto> {
        places::search(&query, MAX_PLACES)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Fetch the newest source list ("Refresh list"). `true` when it was
    /// newer and is now used. A broken list is `BadFile`; the old list
    /// stays.
    pub fn refresh_chart_sources(&self) -> Result<bool, BridgeError> {
        Ok(self.engine.refresh_chart_sources()?)
    }

    /// The size check before a download (network).
    pub fn check_pack(
        &self,
        source_id: String,
        pack_id: String,
    ) -> Result<PackCheckDto, BridgeError> {
        Ok(self.engine.check_pack(&source_id, &pack_id)?.into())
    }

    /// Queue a pack's download; returns the job id at once. `metered`: the
    /// user agreed to use mobile data.
    /// `replace`: the user said yes to "Replace?" (see `ReplaceNeeded`).
    /// `wait_for_wifi`: "Wait for Wi-Fi": the job is listed paused and runs
    /// on Resume; the network flag is not touched (#121).
    pub fn download_pack(
        &self,
        source_id: String,
        pack_id: String,
        metered: bool,
        replace: bool,
        wait_for_wifi: bool,
    ) -> Result<String, BridgeError> {
        Ok(if wait_for_wifi {
            self.engine
                .download_pack_on_wifi(&source_id, &pack_id, replace)?
        } else if replace {
            self.engine
                .download_pack_replacing(&source_id, &pack_id, metered)?
        } else {
            self.engine.download_pack(&source_id, &pack_id, metered)?
        })
    }

    pub fn pause_download(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.pause_download(&id)?)
    }

    /// Pause a job because Android's time limit for the background
    /// service ran out: it shows "Paused by Android after 6 hours".
    pub fn pause_for_timeout(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.pause_for_timeout(&id)?)
    }

    /// Pause a job because Android refused the background service.
    pub fn pause_for_service_refused(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.pause_for_service_refused(&id)?)
    }

    /// `metered`: the user agreed to use mobile data.
    /// `replace`: the user said yes to "Replace?" (see `ReplaceNeeded`).
    pub fn resume_download(
        &self,
        id: String,
        metered: bool,
        replace: bool,
    ) -> Result<(), BridgeError> {
        if replace {
            self.engine.resume_download_replacing(&id, metered)?;
        } else {
            self.engine.resume_download(&id, metered)?;
        }
        Ok(())
    }

    pub fn cancel_download(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.cancel_download(&id)?)
    }

    /// The app reports whether the network is metered (mobile data).
    pub fn set_metered(&self, metered: bool) {
        self.engine.set_metered(metered);
    }

    /// "Check for updates" (network: one HEAD per installed pack). Nothing
    /// is downloaded.
    pub fn check_updates(&self) -> Result<Vec<PackUpdateDto>, BridgeError> {
        Ok(self
            .engine
            .check_updates()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Every job: queued, running, paused, failed and recently finished.
    pub fn downloads(&self) -> Vec<DownloadJobDto> {
        self.engine
            .downloads()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Pack folders a download made.
    pub fn installed_packs(&self) -> Vec<InstalledPackDto> {
        self.engine
            .installed_packs()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    // GPX. All four calls are async: they read or write whole files and
    // run on the bridge's worker threads, never the UI thread. Paths, not
    // bytes.

    /// What the file holds, with duplicates flagged. A whole-file error is
    /// `BadFile`, and the message names the file.
    pub fn gpx_preview(&self, path: String) -> Result<GpxPreviewDto, BridgeError> {
        Ok(self.engine.gpx_preview(&PathBuf::from(path))?.into())
    }

    /// Import the selected items (see `GpxSelectionDto`). Sends `DataChanged`.
    pub fn gpx_import(
        &self,
        path: String,
        sel: GpxSelectionDto,
    ) -> Result<GpxImportReportDto, BridgeError> {
        Ok(self
            .engine
            .gpx_import(&PathBuf::from(path), &sel.into())?
            .into())
    }

    /// How many track points an export of `sel` would hold, and whether
    /// that is more than Dhruva reads from one file.
    pub fn gpx_export_check(
        &self,
        sel: ExportSelectionDto,
    ) -> Result<GpxExportCheckDto, BridgeError> {
        let n = self.engine.gpx_export_point_count(&sel.try_into()?)?;
        Ok(export_check(n))
    }

    /// Write `sel` as GPX 1.1 to `path`. Returns how many marks or points
    /// were left out because their position could not be written.
    pub fn gpx_export(&self, sel: ExportSelectionDto, path: String) -> Result<u32, BridgeError> {
        let n = self
            .engine
            .gpx_export(&sel.try_into()?, &PathBuf::from(path))?;
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    // Man overboard. Every call is sync: the press is never queued behind a
    // slow async call, and the others only take the engine's quick lock.

    /// Press MOB. Never an error: a failed save is shown in `save_error`.
    #[frb(sync)]
    pub fn mark_mob(&self) -> MobStateDto {
        self.engine.mark_mob().into()
    }

    #[frb(sync)]
    pub fn silence_mob(&self) {
        self.engine.silence_mob();
    }

    #[frb(sync)]
    pub fn set_mob_target(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.set_mob_target(parse_id(&id)?)?)
    }

    #[frb(sync)]
    pub fn move_mob_mark(&self, id: String, to: LatLonDto) -> Result<(), BridgeError> {
        Ok(self.engine.move_mob_mark(parse_id(&id)?, to.into())?)
    }

    /// Take back the last move of a MOB mark. A mark first placed by hand
    /// goes back to pending.
    #[frb(sync)]
    pub fn undo_mob_move(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.undo_mob_move(parse_id(&id)?)?)
    }

    /// Why the main data file cannot be used, or `None` while it is open.
    #[frb(sync)]
    pub fn data_store_error(&self) -> Option<DataStoreErrorDto> {
        self.engine.data_store_error().map(Into::into)
    }

    /// "Start a new data file": only while the file is damaged. The old
    /// file is kept as a `.bad` copy. Sends `DataStore` and `DataChanged`.
    /// Not sync: it can wait seconds for the track writer.
    pub fn start_new_data_file(&self) -> Result<(), BridgeError> {
        Ok(self.engine.start_new_data_file()?)
    }

    /// A one-off notice about the data file (a missing file was replaced).
    #[frb(sync)]
    pub fn take_data_notice(&self) -> Option<String> {
        self.engine.take_data_notice()
    }

    /// A note about a followed route that came back after a restart.
    #[frb(sync)]
    pub fn follow_note(&self) -> Option<String> {
        self.engine.follow_note()
    }

    #[frb(sync)]
    pub fn mob_state(&self) -> MobStateDto {
        self.engine.mob_state().into()
    }

    /// Why a saved MOB could not be read back at start-up, if so.
    #[frb(sync)]
    pub fn mob_restore_error(&self) -> Option<String> {
        self.engine.mob_restore_error()
    }

    /// Clear the MOB, keeping its marks. `utc_offset_min` is the device's
    /// offset from UTC (east positive), for the saved marks' local-time
    /// names.
    pub fn clear_mob(&self, utc_offset_min: i32) -> Result<MobClearReportDto, BridgeError> {
        Ok(self.engine.clear_mob(utc_offset_min)?.into())
    }

    #[frb(sync)]
    pub fn resume_suspended_route(&self) -> Result<(), BridgeError> {
        Ok(self.engine.resume_suspended_route()?)
    }

    #[frb(sync)]
    pub fn discard_suspended_route(&self) {
        self.engine.discard_suspended_route();
    }

    #[frb(sync)]
    pub fn deactivate_route(&self) {
        self.engine.deactivate_route();
    }

    #[frb(sync)]
    pub fn active_route_id(&self) -> Option<String> {
        self.engine.active_route_id().map(|id| id.to_string())
    }

    /// The engine's own copy of the followed route (not read from main):
    /// the points it follows. Not sync: a route can be big.
    pub fn active_route(&self) -> Option<RouteDto> {
        self.engine.active_route().map(Into::into)
    }

    /// Index of the followed route's next point, with or without a fix.
    #[frb(sync)]
    pub fn active_route_next(&self) -> Option<u32> {
        self.engine
            .active_route_next()
            .map(|i| u32::try_from(i).unwrap_or(u32::MAX))
    }

    /// Make point `to` of the followed route the next one. Refused when
    /// route `route` or its next point `from` is no longer what is
    /// followed, and during a MOB. Not sync: it writes the safety file.
    pub fn go_to_route_point(&self, route: String, from: u32, to: u32) -> Result<(), BridgeError> {
        Ok(self
            .engine
            .go_to_route_point(parse_id(&route)?, from as usize, to as usize)?)
    }

    #[frb(sync)]
    pub fn follow_status(&self) -> Option<FollowStatusDto> {
        self.engine.follow_status().map(Into::into)
    }

    // Tracks.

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

    /// The newest `max` points of the track being recorded, oldest first;
    /// empty when none records. Not sync: it reads the main file.
    pub fn recording_path(&self, max: u32) -> Result<Vec<TrackPointDto>, BridgeError> {
        Ok(self
            .engine
            .recording_path(max as usize)?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// A track records, but no fix it could record has come for 15 s, or
    /// none at all.
    #[frb(sync)]
    pub fn recording_paused(&self) -> bool {
        self.engine.recording_paused()
    }

    /// Give a track a new name (trimmed; blank is refused). Recording goes
    /// on. Not sync: it writes to disk.
    pub fn rename_track(&self, id: String, name: String) -> Result<(), BridgeError> {
        Ok(self.engine.rename_track(parse_id(&id)?, &name)?)
    }

    pub fn get_track(&self, id: String) -> Result<TrackDto, BridgeError> {
        Ok(self.engine.get_track(parse_id(&id)?)?.into())
    }

    pub fn list_tracks(&self) -> Result<Vec<TrackSummaryDto>, BridgeError> {
        Ok(self
            .engine
            .list_tracks()?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub fn delete_track(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.delete_track(parse_id(&id)?)?)
    }
}

// Tides.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TideStationKindDto {
    Tide,
    Current,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TideEventKindDto {
    High,
    Low,
    Slack,
    MaxFlood,
    MaxEbb,
}

impl From<dhruva_tides::EventKind> for TideEventKindDto {
    fn from(k: dhruva_tides::EventKind) -> Self {
        use dhruva_tides::EventKind as K;
        match k {
            K::High => TideEventKindDto::High,
            K::Low => TideEventKindDto::Low,
            K::Slack => TideEventKindDto::Slack,
            K::MaxFlood => TideEventKindDto::MaxFlood,
            K::MaxEbb => TideEventKindDto::MaxEbb,
        }
    }
}

/// A source of tide data (a built-in file or one the user added).
#[derive(Debug, Clone, PartialEq)]
pub struct TideSourceDto {
    pub key: String,
    pub name: String,
    pub builtin: bool,
    pub enabled: bool,
    pub loading: bool,
    pub stations: u32,
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

impl From<dhruva_engine::TideSourceInfo> for TideSourceDto {
    fn from(s: dhruva_engine::TideSourceInfo) -> Self {
        TideSourceDto {
            key: s.key,
            name: s.name,
            builtin: s.builtin,
            enabled: s.enabled,
            loading: s.loading,
            stations: u32::try_from(s.stations).unwrap_or(u32::MAX),
            error: s.error,
            warnings: s.warnings,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TideStationInfoDto {
    pub id: String,
    pub name: String,
    pub kind: TideStationKindDto,
    pub is_reference: bool,
    pub lat: f64,
    pub lon: f64,
    /// IANA zone name of the station.
    pub zone: String,
    pub zone_known: bool,
    pub source_name: String,
    pub data_source: String,
    pub reference_name: Option<String>,
    pub flood_dir_deg: Option<f64>,
    pub ebb_dir_deg: Option<f64>,
}

impl From<dhruva_tides::StationInfo> for TideStationInfoDto {
    fn from(i: dhruva_tides::StationInfo) -> Self {
        TideStationInfoDto {
            id: i.id.0,
            name: i.name,
            kind: match i.kind {
                dhruva_tides::StationKind::Tide => TideStationKindDto::Tide,
                dhruva_tides::StationKind::Current => TideStationKindDto::Current,
            },
            is_reference: i.is_reference,
            lat: i.pos.lat,
            lon: i.pos.lon,
            zone: i.zone,
            zone_known: i.zone_known,
            source_name: i.source_name,
            data_source: i.data_source,
            reference_name: i.reference_name,
            flood_dir_deg: i.flood_dir_deg,
            ebb_dir_deg: i.ebb_dir_deg,
        }
    }
}

/// A station and its state at one time. `value` is metres (tide) or knots
/// (current).
#[derive(Debug, Clone, PartialEq)]
pub struct TideStationStateDto {
    pub info: TideStationInfoDto,
    pub value: f64,
    pub rising: bool,
    pub level_fraction: f64,
    pub direction_deg: Option<f64>,
    pub slack: bool,
    /// Why there is no prediction (value is NaN then).
    pub error: Option<String>,
}

impl From<dhruva_tides::StationState> for TideStationStateDto {
    fn from(s: dhruva_tides::StationState) -> Self {
        TideStationStateDto {
            info: s.info.into(),
            value: s.value,
            rising: s.rising,
            level_fraction: s.level_fraction,
            direction_deg: s.direction_deg,
            slack: s.slack,
            error: s.error,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TideEventDto {
    pub t_ms: i64,
    pub kind: TideEventKindDto,
    pub value: f64,
    /// The station zone's offset from UTC at this event, in seconds.
    pub station_offset_s: i32,
}

/// The curve (a point every 10 minutes) and events of a station.
#[derive(Debug, Clone, PartialEq)]
pub struct TidePredictionDto {
    pub info: TideStationInfoDto,
    pub points_ms: Vec<i64>,
    pub values: Vec<f64>,
    pub events: Vec<TideEventDto>,
    /// The station zone's offset from UTC at the start, in seconds.
    pub station_offset_s: i32,
    /// From the last fix, if there is one.
    pub distance_nm: Option<f64>,
    pub bearing_deg: Option<f64>,
}

impl TidePredictionDto {
    fn from_engine(p: dhruva_tides::Prediction, away: Option<(f64, f64)>) -> Self {
        let events = p
            .events
            .iter()
            .enumerate()
            .map(|(i, e)| TideEventDto {
                t_ms: e.t_s.saturating_mul(1000),
                kind: e.kind.into(),
                value: e.value,
                station_offset_s: p.event_offsets_s.get(i).copied().unwrap_or(p.utc_offset_s),
            })
            .collect();
        TidePredictionDto {
            points_ms: p.points.iter().map(|x| x.0.saturating_mul(1000)).collect(),
            values: p.points.iter().map(|x| x.1).collect(),
            events,
            station_offset_s: p.utc_offset_s,
            distance_nm: away.map(|a| a.0),
            bearing_deg: away.map(|a| a.1),
            info: p.info.into(),
        }
    }
}

/// A station at one moment, for its sheet.
#[derive(Debug, Clone, PartialEq)]
pub struct TideNowDto {
    pub info: TideStationInfoDto,
    pub at_ms: i64,
    /// Metres for a tide, knots (+ flood) for a current.
    pub value: f64,
    pub rising: bool,
    /// Currents: the way the water goes, degrees true.
    pub direction_deg: Option<f64>,
    pub slack: bool,
    /// The next high or low water (tide) or slack (current), within 26 h.
    pub next: Option<TideEventDto>,
    /// From the last fix, if there is one and it is not old.
    pub distance_nm: Option<f64>,
    pub bearing_deg: Option<f64>,
}

impl TideNowDto {
    fn from_engine(n: dhruva_tides::TideNow, away: Option<(f64, f64)>) -> Self {
        TideNowDto {
            at_ms: n.at_s.saturating_mul(1000),
            value: n.value,
            rising: n.rising,
            direction_deg: n.direction_deg,
            slack: n.slack,
            next: n.next.map(|e| TideEventDto {
                t_ms: e.t_s.saturating_mul(1000),
                kind: e.kind.into(),
                value: e.value,
                station_offset_s: n.next_offset_s,
            }),
            distance_nm: away.map(|a| a.0),
            bearing_deg: away.map(|a| a.1),
            info: n.info.into(),
        }
    }
}

/// A calendar day of a station, as UTC times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TideDayDto {
    pub start_ms: i64,
    pub end_ms: i64,
}

impl DhruvaEngine {
    /// The sources, user files first, then the built-in ones.
    #[frb(sync)]
    pub fn tide_sources(&self) -> Vec<TideSourceDto> {
        self.engine
            .tide_sources()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Copy tide files into the data folder and load them. Async: it
    /// copies files.
    pub fn add_tide_files(&self, paths: Vec<String>) -> Result<(), BridgeError> {
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        Ok(self.engine.add_tide_files(&paths)?)
    }

    #[frb(sync)]
    pub fn remove_tide_source(&self, key: String) -> Result<(), BridgeError> {
        Ok(self.engine.remove_tide_source(&key)?)
    }

    #[frb(sync)]
    pub fn move_tide_source(&self, key: String, up: bool) -> Result<(), BridgeError> {
        Ok(self.engine.move_tide_source(&key, up)?)
    }

    #[frb(sync)]
    pub fn set_builtin_tides_enabled(&self, key: String, on: bool) -> Result<(), BridgeError> {
        Ok(self.engine.set_builtin_tides_enabled(&key, on)?)
    }

    /// Stations in the box with their state at `at_ms`, at most `max`.
    /// Async (ruling 9): 300 stations take about 0.4 s.
    pub fn tide_stations_in(
        &self,
        south: f64,
        west: f64,
        north: f64,
        east: f64,
        at_ms: i64,
        max: i32,
    ) -> Result<Vec<TideStationStateDto>, BridgeError> {
        let max = usize::try_from(max).map_err(|_| invalid(format!("bad station count {max}")))?;
        let bounds = dhruva_core::Bounds {
            south,
            west,
            north,
            east,
        };
        Ok(self
            .engine
            .tide_stations_in(bounds, from_ms(at_ms)?, max)
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// The curve and events of a station. Async (ruling 9). A failure
    /// carries the engine's text (ruling 14).
    pub fn tide_prediction(
        &self,
        id: String,
        from_ms_utc: i64,
        to_ms_utc: i64,
    ) -> Result<TidePredictionDto, BridgeError> {
        let (p, away) =
            self.engine
                .tide_prediction(&id, from_ms(from_ms_utc)?, from_ms(to_ms_utc)?)?;
        Ok(TidePredictionDto::from_engine(p, away))
    }

    /// A station at `at_ms_utc` with its next turn. Async, like
    /// `tide_prediction`; a station with no prediction is an error.
    pub fn tide_now(&self, id: String, at_ms_utc: i64) -> Result<TideNowDto, BridgeError> {
        let (n, away) = self.engine.tide_now(&id, from_ms(at_ms_utc)?)?;
        Ok(TideNowDto::from_engine(n, away))
    }

    /// The UTC start and end of a calendar day in the station's zone.
    #[frb(sync)]
    pub fn tide_station_day(
        &self,
        id: String,
        year: i32,
        month: i32,
        day: i32,
    ) -> Result<TideDayDto, BridgeError> {
        let date = u32::try_from(month)
            .ok()
            .zip(u32::try_from(day).ok())
            .and_then(|(m, d)| chrono::NaiveDate::from_ymd_opt(year, m, d))
            .ok_or_else(|| invalid(format!("bad date {year}-{month}-{day}")))?;
        let (a, b) = self.engine.tide_station_day(&id, date)?;
        Ok(TideDayDto {
            start_ms: a.timestamp_millis(),
            end_ms: b.timestamp_millis(),
        })
    }
}

// Plugins (plan Task 15). Everything a plugin gives (layers, panels,
// notices, drafts) is stored and served by the engine; these types only
// carry it to the app. Rules for the calls on `DhruvaEngine` below:
//
// - A call that is only a lookup in memory, or a message to the plugin
//   system, is `#[frb(sync)]`.
// - A call that reads or writes `plugins.sqlite`, a plugin file or a package
//   is not (issue #50: nothing on the UI isolate waits on a disk).
// - `plugin_layer_tile` may wait on a plugin layer's work for a while. It
//   never uses the bridge's shared worker pool (chart tiles use that one):
//   it hands the work to a pool of its own and awaits the answer.
// - Ids the engine counts (offer tokens, file requests, job and notice ids)
//   are u64 there and i64 here with the same bits: Dart's int is 64 bits.

/// The folder under the data folder where a package waits between
/// `plugin_inspect` and `plugin_install`.
const PLUGIN_STAGING: &str = "plugin-staging";
/// A staged package older than this is not used by any offer any more
/// (offers live 10 minutes).
const PLUGIN_STAGING_LIFE_S: u64 = 15 * 60;
/// Threads of the pool that runs plugin tiles.
const PLUGIN_TILE_WORKERS: usize = 2;
/// Plugin tiles that may wait for a thread. More is "busy": the app asks
/// again, nothing is answered with an empty tile.
const PLUGIN_TILE_QUEUE: usize = 16;
/// The engine accepts panels 16 levels deep. The bridge keeps its own
/// bound, so a tree that got past the engine cannot overflow its stack.
const UI_DEPTH_MAX: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionDto {
    Position,
    RoutesRead,
    Notices,
    Propose,
    Files,
    Network,
    FieldsRead,
    ChartQuery,
}

impl From<proto::Permission> for PermissionDto {
    fn from(p: proto::Permission) -> Self {
        match p {
            proto::Permission::Position => PermissionDto::Position,
            proto::Permission::RoutesRead => PermissionDto::RoutesRead,
            proto::Permission::Notices => PermissionDto::Notices,
            proto::Permission::Propose => PermissionDto::Propose,
            proto::Permission::Files => PermissionDto::Files,
            proto::Permission::Network => PermissionDto::Network,
            proto::Permission::FieldsRead => PermissionDto::FieldsRead,
            proto::Permission::ChartQuery => PermissionDto::ChartQuery,
        }
    }
}

impl From<PermissionDto> for proto::Permission {
    fn from(p: PermissionDto) -> Self {
        match p {
            PermissionDto::Position => proto::Permission::Position,
            PermissionDto::RoutesRead => proto::Permission::RoutesRead,
            PermissionDto::Notices => proto::Permission::Notices,
            PermissionDto::Propose => proto::Permission::Propose,
            PermissionDto::Files => proto::Permission::Files,
            PermissionDto::Network => proto::Permission::Network,
            PermissionDto::FieldsRead => proto::Permission::FieldsRead,
            PermissionDto::ChartQuery => proto::Permission::ChartQuery,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginLevelDto {
    Info,
    Warning,
}

impl From<proto::Level> for PluginLevelDto {
    fn from(l: proto::Level) -> Self {
        match l {
            proto::Level::Info => PluginLevelDto::Info,
            proto::Level::Warning => PluginLevelDto::Warning,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginStateDto {
    /// Switched off by the user (or the master switch).
    Off,
    /// Waiting for the host, or loading.
    Starting,
    Running,
    /// A fault; layers and panels stay, marked stopped. `state_reason`
    /// says why.
    Stopped,
    /// Turned off by the engine until the user turns it on again.
    /// `state_reason` says why.
    TurnedOff,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginHostDto {
    /// The host for plugins under GPL-compatible licences.
    Gpl,
    /// The second host, for all other licences.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginPermissionDto {
    pub permission: PermissionDto,
    /// The plugin's own reason, plain text.
    pub reason: String,
    pub granted: bool,
}

/// One row of Settings → Plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfoDto {
    pub id: String,
    pub name: String,
    /// The icon name the plugin asks for; the app may not know it.
    pub icon: Option<String>,
    pub version: String,
    pub author: String,
    pub licence: String,
    pub signed: bool,
    /// 8 groups of 4 hex digits.
    pub key_fingerprint: Option<String>,
    pub state: PluginStateDto,
    pub state_reason: Option<String>,
    pub permissions: Vec<PluginPermissionDto>,
    pub memory_bytes: i64,
    pub storage_used_bytes: i64,
    pub storage_bytes: i64,
    pub built_in: bool,
    pub host: PluginHostDto,
    pub notices_muted: bool,
}

fn plugin_state_dto(
    state: dhruva_engine::plugins::PluginState,
) -> (PluginStateDto, Option<String>) {
    use dhruva_engine::plugins::PluginState;
    match state {
        PluginState::Off => (PluginStateDto::Off, None),
        PluginState::Starting => (PluginStateDto::Starting, None),
        PluginState::Running => (PluginStateDto::Running, None),
        PluginState::Stopped { reason } => (PluginStateDto::Stopped, Some(reason)),
        PluginState::TurnedOff { reason } => (PluginStateDto::TurnedOff, Some(reason)),
    }
}

impl From<dhruva_engine::PluginInfo> for PluginInfoDto {
    fn from(i: dhruva_engine::PluginInfo) -> Self {
        let (state, state_reason) = plugin_state_dto(i.state);
        PluginInfoDto {
            id: i.id,
            name: i.name,
            icon: i.icon,
            version: i.version,
            author: i.author,
            licence: i.licence,
            signed: i.signed,
            key_fingerprint: i.key_fingerprint,
            state,
            state_reason,
            permissions: i
                .permissions
                .into_iter()
                .map(|(p, reason, granted)| PluginPermissionDto {
                    permission: p.into(),
                    reason,
                    granted,
                })
                .collect(),
            memory_bytes: bytes_i64(i.memory_bytes),
            storage_used_bytes: bytes_i64(i.storage_used_bytes),
            storage_bytes: bytes_i64(i.storage_bytes),
            built_in: i.built_in,
            host: match i.host {
                dhruva_engine::HostKind::Gpl => PluginHostDto::Gpl,
                dhruva_engine::HostKind::Other => PluginHostDto::Other,
            },
            notices_muted: i.notices_muted,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustDto {
    /// Never seen this plugin id.
    NewPlugin,
    /// Signed by the key already trusted for this id.
    SameKey,
    /// An update of an unsigned plugin, unsigned too.
    UnsignedUpdate,
    /// A different key than the trusted one (or a signature appeared or
    /// vanished): the author changed. Install only with `accept_new_key`.
    DifferentKey,
    /// The version is not newer than the installed one: it never installs.
    Downgrade,
}

/// What `plugin.toml` says.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginManifestDto {
    pub id: String,
    pub name: String,
    /// The icon name the plugin asks for; the app may not know it.
    pub icon: Option<String>,
    pub version: String,
    /// The plugin API it was written for.
    pub api: String,
    pub author: String,
    pub licence: String,
    pub source: Option<String>,
    pub description: String,
    /// Permission and the plugin's reason.
    pub permissions: Vec<PluginPermissionDto>,
    /// Network hosts: `api.example.org`, or `*.example.org` for any name
    /// under it. Always HTTPS.
    pub hosts: Vec<String>,
    pub memory_bytes: i64,
    pub storage_bytes: i64,
}

/// What the install screen shows.
#[derive(Debug, Clone, PartialEq)]
pub struct InstallOfferDto {
    /// Pass to `plugin_install`. The offer waits 10 minutes.
    pub token: i64,
    pub manifest: PluginManifestDto,
    pub signed: bool,
    /// 8 groups of 4 hex digits.
    pub key_fingerprint: Option<String>,
    pub trust: TrustDto,
    /// Permissions this version asks for that the installed one did not
    /// have (all of them for a new plugin).
    pub new_permissions: Vec<PermissionDto>,
    /// Hosts that are new in the same way.
    pub new_hosts: Vec<String>,
    /// On an update that asks for more memory: what the installed version
    /// had. `None` for a new plugin, and when the limit is not higher.
    pub memory_raised_from_bytes: Option<i64>,
    /// The same for storage.
    pub storage_raised_from_bytes: Option<i64>,
    /// "It can send your boat's position to: …"
    pub position_and_network: bool,
}

/// A byte count for Dart's 64-bit int (u64 would arrive as a BigInt).
fn bytes_i64(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn host_rule_text(h: &dhruva_engine::plugins::package::HostRule) -> String {
    use dhruva_engine::plugins::package::HostRule;
    match h {
        HostRule::Exact(n) => n.clone(),
        HostRule::Wildcard(n) => format!("*.{n}"),
    }
}

impl From<dhruva_engine::InstallOffer> for InstallOfferDto {
    fn from(o: dhruva_engine::InstallOffer) -> Self {
        use dhruva_engine::plugins::package::{Signature, Trust};
        let key_fingerprint = o.key_fingerprint();
        let m = o.manifest;
        InstallOfferDto {
            token: o.token as i64,
            manifest: PluginManifestDto {
                id: m.id,
                name: m.name,
                icon: m.icon,
                version: m.version.to_string(),
                api: m.api.to_string(),
                author: m.author,
                licence: m.licence,
                source: m.source,
                description: m.description,
                permissions: m
                    .permissions
                    .into_iter()
                    .map(|(p, reason)| PluginPermissionDto {
                        permission: p.into(),
                        reason,
                        // Nothing is granted before the install.
                        granted: false,
                    })
                    .collect(),
                hosts: m.hosts.iter().map(host_rule_text).collect(),
                memory_bytes: bytes_i64(m.memory_bytes),
                storage_bytes: bytes_i64(m.storage_bytes),
            },
            signed: matches!(o.signature, Signature::Signed { .. }),
            key_fingerprint,
            trust: match o.trust {
                Trust::New => TrustDto::NewPlugin,
                Trust::SameKey => TrustDto::SameKey,
                Trust::UnsignedUpdate => TrustDto::UnsignedUpdate,
                Trust::DifferentKey => TrustDto::DifferentKey,
                Trust::Downgrade => TrustDto::Downgrade,
            },
            new_permissions: o.new_permissions.into_iter().map(Into::into).collect(),
            new_hosts: o.new_hosts.iter().map(host_rule_text).collect(),
            memory_raised_from_bytes: o.memory_raised_from_bytes.map(bytes_i64),
            storage_raised_from_bytes: o.storage_raised_from_bytes.map(bytes_i64),
            position_and_network: o.position_and_network,
        }
    }
}

// Panels.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiKindDto {
    Column,
    Row,
    /// `label` is the title.
    Section,
    Divider,
    /// `text`, `text_style`.
    Text,
    /// `label`, `number`, `quantity`.
    Value,
    /// `facts`.
    Facts,
    /// `columns`, `rows`.
    Table,
    /// `chart`.
    Chart,
    /// `job` (cancel with it), `fraction` (none: unknown), `text`.
    Progress,
    /// `level`, `text`.
    Status,
    /// `label`, `on`.
    Toggle,
    /// `label`, `options`, `selected`.
    Choice,
    /// `label`, `number` (the value), `min`, `max`, `step`, `quantity`,
    /// `slider`.
    Number,
    /// `label`, `text` (the value), `max_len`.
    TextField,
    /// `label`, `utc_ms`.
    DateTime,
    /// `label`, `at` (none: not set).
    Position,
    /// `label`, `text` (the picked file's name, if any).
    File,
    /// `label`, `button_style`.
    Button,
    /// `label`, `area` (none: not set).
    Area,
    /// `columns`, `cells` (rows of typed cells).
    DataTable,
    /// `chart` (its `y` is the quantity of the y axis).
    DataChart,
    /// `label`, `pick_rows`, `picked_row` (none: none is picked).
    Rows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStyleDto {
    Body,
    Caption,
    Heading,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantityDto {
    DistanceNm,
    SpeedKn,
    BearingDegTrue,
    DepthM,
    PressureHpa,
    TemperatureC,
    DurationH,
    Count,
    /// Relative to the boat's heading: port and starboard, never converted.
    AngleRelDeg,
    HeightM,
    RainMmH,
    Percent,
    SpeedMps,
    /// A time of day (UTC ms), shown in the user's time zone.
    TimeUtc,
    DurationMin,
    VolumeL,
    FlowLH,
}

/// A box in degrees. `west` above `east` means it crosses 180°.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoBoxDto {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiCellKind {
    /// `number`, `quantity`.
    Number,
    /// `utc_ms`.
    Time,
    /// `at`.
    Position,
    /// `text`.
    Text,
    /// An age: `utc_ms` is since when, `old_after_ms` when it counts as old.
    Age,
    /// The value here of the first of `field_ids` that has data.
    FieldHere,
}

/// One cell of a data table: `kind` says which field is set.
#[derive(Debug, Clone, PartialEq)]
pub struct UiCellDto {
    pub kind: UiCellKind,
    pub number: Option<f64>,
    pub quantity: Option<QuantityDto>,
    pub utc_ms: Option<i64>,
    pub at: Option<LatLonDto>,
    pub text: Option<String>,
    pub old_after_ms: Option<i64>,
    pub field_ids: Vec<String>,
}

/// One row a person can pick.
#[derive(Debug, Clone, PartialEq)]
pub struct UiRowDto {
    pub id: String,
    pub title: String,
    pub detail: Vec<UiCellDto>,
    pub value: Option<UiCellDto>,
    pub level: PluginLevelDto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiChartKindDto {
    Line,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAxisDto {
    Time,
    DistanceNm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyleDto {
    Normal,
    Primary,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiFactDto {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiPointDto {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiSeriesDto {
    pub name: String,
    pub points: Vec<UiPointDto>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiChartDto {
    pub kind: UiChartKindDto,
    pub x: UiAxisDto,
    /// The y axis's quantity (a data chart; none for a plain chart).
    pub y: Option<QuantityDto>,
    pub series: Vec<UiSeriesDto>,
}

/// One widget of a panel, flat: `kind` says which fields are set (see
/// [`UiKindDto`]). Lists the widget does not use are empty.
#[derive(Debug, Clone, PartialEq)]
pub struct UiNodeDto {
    /// Unique in the panel; actions name it.
    pub id: String,
    pub kind: UiKindDto,
    pub children: Vec<UiNodeDto>,
    pub label: Option<String>,
    pub text: Option<String>,
    pub text_style: Option<TextStyleDto>,
    pub quantity: Option<QuantityDto>,
    pub number: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub slider: Option<bool>,
    pub facts: Vec<UiFactDto>,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub chart: Option<UiChartDto>,
    pub job: Option<i64>,
    pub fraction: Option<f32>,
    pub level: Option<PluginLevelDto>,
    pub on: Option<bool>,
    pub options: Vec<String>,
    pub selected: Option<u32>,
    pub max_len: Option<u32>,
    pub utc_ms: Option<i64>,
    pub at: Option<LatLonDto>,
    pub button_style: Option<ButtonStyleDto>,
    pub area: Option<GeoBoxDto>,
    /// A data table's rows.
    pub cells: Vec<Vec<UiCellDto>>,
    /// The name of the place `at`, shown instead of the coordinates.
    pub place_name: Option<String>,
    /// Set: this node and everything in it is greyed out. The text says why;
    /// it may be empty.
    pub off: Option<String>,
    /// Display hints the plugin put on the node; the app may ignore them.
    pub hints: Vec<UiHintDto>,
    pub pick_rows: Vec<UiRowDto>,
    pub picked_row: Option<String>,
}

/// One display hint of a panel node, such as `area` = `view`.
#[derive(Debug, Clone, PartialEq)]
pub struct UiHintDto {
    pub name: String,
    pub value: String,
}

fn ui_leaf(id: String, kind: UiKindDto) -> UiNodeDto {
    UiNodeDto {
        id,
        kind,
        children: Vec::new(),
        label: None,
        text: None,
        text_style: None,
        quantity: None,
        number: None,
        min: None,
        max: None,
        step: None,
        slider: None,
        facts: Vec::new(),
        columns: Vec::new(),
        rows: Vec::new(),
        chart: None,
        job: None,
        fraction: None,
        level: None,
        on: None,
        options: Vec::new(),
        selected: None,
        max_len: None,
        utc_ms: None,
        at: None,
        button_style: None,
        area: None,
        cells: Vec::new(),
        place_name: None,
        off: None,
        hints: Vec::new(),
        pick_rows: Vec::new(),
        picked_row: None,
    }
}

fn quantity_dto(q: proto::Quantity) -> QuantityDto {
    match q {
        proto::Quantity::DistanceNm => QuantityDto::DistanceNm,
        proto::Quantity::SpeedKn => QuantityDto::SpeedKn,
        proto::Quantity::BearingDegTrue => QuantityDto::BearingDegTrue,
        proto::Quantity::DepthM => QuantityDto::DepthM,
        proto::Quantity::PressureHpa => QuantityDto::PressureHpa,
        proto::Quantity::TemperatureC => QuantityDto::TemperatureC,
        proto::Quantity::DurationH => QuantityDto::DurationH,
        proto::Quantity::Count => QuantityDto::Count,
        proto::Quantity::AngleRelDeg => QuantityDto::AngleRelDeg,
        proto::Quantity::HeightM => QuantityDto::HeightM,
        proto::Quantity::RainMmH => QuantityDto::RainMmH,
        proto::Quantity::Percent => QuantityDto::Percent,
        proto::Quantity::SpeedMps => QuantityDto::SpeedMps,
        proto::Quantity::TimeUtc => QuantityDto::TimeUtc,
        proto::Quantity::DurationMin => QuantityDto::DurationMin,
        proto::Quantity::VolumeL => QuantityDto::VolumeL,
        proto::Quantity::FlowLH => QuantityDto::FlowLH,
    }
}

fn latlon_dto(p: proto::LatLon) -> LatLonDto {
    LatLonDto {
        lat: p.lat_deg,
        lon: p.lon_deg,
    }
}

fn geo_box_dto(b: proto::GeoBox) -> GeoBoxDto {
    GeoBoxDto {
        south: b.south_deg,
        west: b.west_deg,
        north: b.north_deg,
        east: b.east_deg,
    }
}

fn cell_dto(c: &proto::Cell) -> UiCellDto {
    let mut d = UiCellDto {
        kind: UiCellKind::Text,
        number: None,
        quantity: None,
        utc_ms: None,
        at: None,
        text: None,
        old_after_ms: None,
        field_ids: Vec::new(),
    };
    match c {
        proto::Cell::Number(n, q) => {
            d.kind = UiCellKind::Number;
            d.number = Some(*n);
            d.quantity = Some(quantity_dto(*q));
        }
        proto::Cell::Time(ms) => {
            d.kind = UiCellKind::Time;
            d.utc_ms = Some(*ms);
        }
        proto::Cell::Position(p) => {
            d.kind = UiCellKind::Position;
            d.at = Some(latlon_dto(*p));
        }
        proto::Cell::Text(t) => d.text = Some(t.clone()),
        proto::Cell::Age(a) => {
            d.kind = UiCellKind::Age;
            d.utc_ms = Some(a.since_ms);
            d.old_after_ms = a.old_after_ms.map(|v| i64::try_from(v).unwrap_or(i64::MAX));
        }
        proto::Cell::FieldHere(ids) => {
            d.kind = UiCellKind::FieldHere;
            d.field_ids = ids.clone();
        }
    }
    d
}

fn chart_dto(
    kind: &proto::ChartKind,
    x: &proto::Axis,
    y: Option<proto::Quantity>,
    series: &[proto::Series],
) -> UiChartDto {
    UiChartDto {
        kind: match kind {
            proto::ChartKind::Line => UiChartKindDto::Line,
            proto::ChartKind::Bar => UiChartKindDto::Bar,
        },
        x: match x {
            proto::Axis::Time => UiAxisDto::Time,
            proto::Axis::DistanceNm => UiAxisDto::DistanceNm,
        },
        y: y.map(quantity_dto),
        series: series
            .iter()
            .map(|s| UiSeriesDto {
                name: s.name.clone(),
                points: s.points.iter().map(|&(x, y)| UiPointDto { x, y }).collect(),
            })
            .collect(),
    }
}

fn ui_node_at(n: &proto::UiNode, depth: usize) -> UiNodeDto {
    use proto::UiKind as K;
    let mut d = ui_leaf(n.id.clone(), UiKindDto::Column);
    d.off = n.off.clone();
    d.hints = n
        .hints
        .iter()
        .map(|(name, value)| UiHintDto {
            name: name.clone(),
            value: value.clone(),
        })
        .collect();
    match &n.kind {
        K::Column => d.kind = UiKindDto::Column,
        K::Row => d.kind = UiKindDto::Row,
        K::Section { title } => {
            d.kind = UiKindDto::Section;
            d.label = Some(title.clone());
        }
        K::Divider => d.kind = UiKindDto::Divider,
        K::Text { text, style } => {
            d.kind = UiKindDto::Text;
            d.text = Some(text.clone());
            d.text_style = Some(match style {
                proto::TextStyle::Body => TextStyleDto::Body,
                proto::TextStyle::Caption => TextStyleDto::Caption,
                proto::TextStyle::Heading => TextStyleDto::Heading,
                proto::TextStyle::Warning => TextStyleDto::Warning,
            });
        }
        K::Value {
            label,
            number,
            quantity,
        } => {
            d.kind = UiKindDto::Value;
            d.label = Some(label.clone());
            d.number = Some(*number);
            d.quantity = Some(quantity_dto(*quantity));
        }
        K::Facts { rows } => {
            d.kind = UiKindDto::Facts;
            d.facts = rows
                .iter()
                .map(|(label, value)| UiFactDto {
                    label: label.clone(),
                    value: value.clone(),
                })
                .collect();
        }
        K::Table { columns, rows } => {
            d.kind = UiKindDto::Table;
            d.columns = columns.clone();
            d.rows = rows.clone();
        }
        K::Chart { kind, x, series } => {
            d.kind = UiKindDto::Chart;
            d.chart = Some(chart_dto(kind, x, None, series));
        }
        K::DataChart { kind, x, y, series } => {
            d.kind = UiKindDto::DataChart;
            d.chart = Some(chart_dto(kind, x, Some(*y), series));
        }
        K::DataTable { columns, rows } => {
            d.kind = UiKindDto::DataTable;
            d.columns = columns.clone();
            d.cells = rows
                .iter()
                .map(|r| r.iter().map(cell_dto).collect())
                .collect();
        }
        K::Rows {
            label,
            rows,
            selected,
        } => {
            d.kind = UiKindDto::Rows;
            d.label = Some(label.clone());
            d.picked_row = selected.clone();
            d.pick_rows = rows
                .iter()
                .map(|r| UiRowDto {
                    id: r.id.clone(),
                    title: r.title.clone(),
                    detail: r.detail.iter().map(cell_dto).collect(),
                    value: r.value.as_ref().map(cell_dto),
                    level: r.level.into(),
                })
                .collect();
        }
        K::Area { label, at } => {
            d.kind = UiKindDto::Area;
            d.label = Some(label.clone());
            d.area = at.map(geo_box_dto);
        }
        K::Progress {
            job,
            fraction,
            text,
        } => {
            d.kind = UiKindDto::Progress;
            d.job = job.map(|j| j as i64);
            d.fraction = *fraction;
            d.text = Some(text.clone());
        }
        K::Status { level, text } => {
            d.kind = UiKindDto::Status;
            d.level = Some((*level).into());
            d.text = Some(text.clone());
        }
        K::Toggle { label, on } => {
            d.kind = UiKindDto::Toggle;
            d.label = Some(label.clone());
            d.on = Some(*on);
        }
        K::Choice {
            label,
            options,
            selected,
        } => {
            d.kind = UiKindDto::Choice;
            d.label = Some(label.clone());
            d.options = options.clone();
            d.selected = Some(*selected);
        }
        K::Number {
            label,
            value,
            min,
            max,
            step,
            quantity,
            slider,
        } => {
            d.kind = UiKindDto::Number;
            d.label = Some(label.clone());
            d.number = Some(*value);
            d.min = Some(*min);
            d.max = Some(*max);
            d.step = Some(*step);
            d.quantity = Some(quantity_dto(*quantity));
            d.slider = Some(*slider);
        }
        K::TextField {
            label,
            value,
            max_len,
        } => {
            d.kind = UiKindDto::TextField;
            d.label = Some(label.clone());
            d.text = Some(value.clone());
            d.max_len = Some(*max_len);
        }
        K::DateTime { label, utc_ms } => {
            d.kind = UiKindDto::DateTime;
            d.label = Some(label.clone());
            d.utc_ms = Some(*utc_ms);
        }
        K::Position { label, at, name } => {
            d.kind = UiKindDto::Position;
            d.place_name = name.clone();
            d.label = Some(label.clone());
            d.at = at.map(|p| LatLonDto {
                lat: p.lat_deg,
                lon: p.lon_deg,
            });
        }
        K::File { label, name } => {
            d.kind = UiKindDto::File;
            d.label = Some(label.clone());
            d.text = name.clone();
        }
        K::Button { label, style } => {
            d.kind = UiKindDto::Button;
            d.label = Some(label.clone());
            d.button_style = Some(match style {
                proto::ButtonStyle::Normal => ButtonStyleDto::Normal,
                proto::ButtonStyle::Primary => ButtonStyleDto::Primary,
                proto::ButtonStyle::Danger => ButtonStyleDto::Danger,
            });
        }
    }
    if depth < UI_DEPTH_MAX {
        d.children = n
            .children
            .iter()
            .map(|c| ui_node_at(c, depth + 1))
            .collect();
    }
    d
}

/// A panel tree for the app. Nodes deeper than [`UI_DEPTH_MAX`] are left out.
fn ui_node_dto(n: &proto::UiNode) -> UiNodeDto {
    ui_node_at(n, 0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiActionKind {
    Press,
    /// `on`
    SetBool,
    /// `index`
    SetChoice,
    /// `number`
    SetNumber,
    /// `text`
    SetText,
    /// `utc_ms`
    SetDateTime,
    /// `at`, and `name` if the person picked a mark
    SetPosition,
    /// `area`
    SetArea,
    /// `text`: the row's id
    PickRow,
}

/// What a person did in a panel. `kind` says which field must be set.
#[derive(Debug, Clone, PartialEq)]
pub struct UiActionDto {
    pub kind: UiActionKind,
    pub on: Option<bool>,
    pub index: Option<u32>,
    pub number: Option<f64>,
    pub text: Option<String>,
    pub utc_ms: Option<i64>,
    pub at: Option<LatLonDto>,
    pub area: Option<GeoBoxDto>,
    pub name: Option<String>,
}

impl TryFrom<UiActionDto> for proto::UiAction {
    type Error = BridgeError;

    fn try_from(a: UiActionDto) -> Result<Self, BridgeError> {
        let need = |what: &str| invalid(format!("the action needs {what}"));
        Ok(match a.kind {
            UiActionKind::PickRow => proto::UiAction::PickRow(a.text.ok_or_else(|| need("text"))?),
            UiActionKind::Press => proto::UiAction::Press,
            UiActionKind::SetBool => proto::UiAction::SetBool(a.on.ok_or_else(|| need("on"))?),
            UiActionKind::SetChoice => {
                proto::UiAction::SetChoice(a.index.ok_or_else(|| need("index"))?)
            }
            UiActionKind::SetNumber => {
                let n = a.number.ok_or_else(|| need("number"))?;
                if !n.is_finite() {
                    return Err(invalid("the number is not finite".into()));
                }
                proto::UiAction::SetNumber(n)
            }
            UiActionKind::SetText => proto::UiAction::SetText(a.text.ok_or_else(|| need("text"))?),
            UiActionKind::SetDateTime => {
                proto::UiAction::SetDateTime(a.utc_ms.ok_or_else(|| need("utc_ms"))?)
            }
            UiActionKind::SetPosition => {
                let p = a.at.ok_or_else(|| need("at"))?;
                if !p.lat.is_finite()
                    || !p.lon.is_finite()
                    || p.lat.abs() > 90.0
                    || p.lon.abs() > 180.0
                {
                    return Err(invalid("the position is off the globe".into()));
                }
                proto::UiAction::SetPosition(proto::PickedPlace {
                    at: proto::LatLon {
                        lat_deg: p.lat,
                        lon_deg: p.lon,
                    },
                    name: a.name,
                })
            }
            UiActionKind::SetArea => {
                let b = a.area.ok_or_else(|| need("area"))?;
                let lat_ok = |v: f64| v.is_finite() && v.abs() <= 90.0;
                let lon_ok = |v: f64| v.is_finite() && v.abs() <= 180.0;
                if !lat_ok(b.south)
                    || !lat_ok(b.north)
                    || !lon_ok(b.west)
                    || !lon_ok(b.east)
                    || b.south > b.north
                {
                    return Err(invalid("the area is off the globe".into()));
                }
                proto::UiAction::SetArea(proto::GeoBox {
                    south_deg: b.south,
                    west_deg: b.west,
                    north_deg: b.north,
                    east_deg: b.east,
                })
            }
        })
    }
}

// Layers, notices, events.

/// A panel a plugin offers: the Menu has a row for it. Also one of a plugin
/// the engine stopped or turned off, with `stopped` saying why.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginPanelInfoDto {
    pub plugin: String,
    pub panel: String,
    /// The panel's own title, plain text.
    pub title: String,
    /// Listed in the Menu.
    pub menu: bool,
    pub stopped: Option<PluginStoppedDto>,
}

/// Why a plugin's panel is not there.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginStoppedDto {
    /// `Stopped`, `TurnedOff` or, while it loads again, `Starting`.
    pub state: PluginStateDto,
    pub reason: Option<String>,
    /// Stopped because storage is nearly full: it comes back by itself.
    pub low_storage: bool,
}

/// The row of one plugin layer under Layers.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginLayerInfoDto {
    pub plugin: String,
    pub layer: String,
    pub name: String,
    pub on: bool,
    /// 0.1 to 1.0
    pub opacity: f32,
    /// The plugin was stopped by a fault: the layer is kept, not updated.
    pub stopped: bool,
    /// A time-based layer: which features show depends on the time.
    pub timed: bool,
    /// Which set of features shows now (0 for a plain layer). A new number
    /// means the layer's tiles are out of date: ask for them again.
    pub time_state: u32,
}

impl From<dhruva_engine::plugins::PluginLayerInfo> for PluginLayerInfoDto {
    fn from(l: dhruva_engine::plugins::PluginLayerInfo) -> Self {
        PluginLayerInfoDto {
            plugin: l.plugin,
            layer: l.layer,
            name: l.name,
            on: l.on,
            opacity: l.opacity,
            stopped: l.stopped,
            timed: l.timed,
            time_state: l.time_state,
        }
    }
}

// Fields and the chart time (design §5.3). The engine
// keeps the fields, the chart time and the drawing; these types carry what
// the app shows.

/// How a field layer is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldLookDto {
    Barbs,
    Arrows,
    Isolines,
    IsolinesFine,
    Shading,
    Numbers,
}

impl From<dhruva_engine::plugins::field_render::FieldLook> for FieldLookDto {
    fn from(l: dhruva_engine::plugins::field_render::FieldLook) -> Self {
        use dhruva_engine::plugins::field_render::FieldLook as L;
        match l {
            L::Barbs => FieldLookDto::Barbs,
            L::Arrows => FieldLookDto::Arrows,
            L::Isolines => FieldLookDto::Isolines,
            L::IsolinesFine => FieldLookDto::IsolinesFine,
            L::Shading => FieldLookDto::Shading,
            L::Numbers => FieldLookDto::Numbers,
        }
    }
}

impl From<FieldLookDto> for dhruva_engine::plugins::field_render::FieldLook {
    fn from(l: FieldLookDto) -> Self {
        use dhruva_engine::plugins::field_render::FieldLook as L;
        match l {
            FieldLookDto::Barbs => L::Barbs,
            FieldLookDto::Arrows => L::Arrows,
            FieldLookDto::Isolines => L::Isolines,
            FieldLookDto::IsolinesFine => L::IsolinesFine,
            FieldLookDto::Shading => L::Shading,
            FieldLookDto::Numbers => L::Numbers,
        }
    }
}

/// What a field holds, as far as the app tells them apart (the sailing set).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldQuantityDto {
    Wind,
    Gust,
    Pressure,
    WaveHeight,
    WaveDirection,
    WavePeriod,
    Rain,
    Current,
    /// Anything else (not shown by a layer today).
    Other,
}

impl From<proto::FieldQuantity> for FieldQuantityDto {
    fn from(q: proto::FieldQuantity) -> Self {
        use proto::FieldQuantity as Q;
        match q {
            Q::WindMps => FieldQuantityDto::Wind,
            Q::GustMps => FieldQuantityDto::Gust,
            Q::PressureMslPa => FieldQuantityDto::Pressure,
            Q::WaveHeightM => FieldQuantityDto::WaveHeight,
            Q::WaveDirMeanFromDeg | Q::WaveDirPeakFromDeg => FieldQuantityDto::WaveDirection,
            Q::WavePeriodMeanS | Q::WavePeriodPeakS => FieldQuantityDto::WavePeriod,
            Q::RainRateKgM2S => FieldQuantityDto::Rain,
            Q::CurrentMps => FieldQuantityDto::Current,
            _ => FieldQuantityDto::Other,
        }
    }
}

/// The row of one field layer under Layers.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldLayerDto {
    pub id: String,
    /// The id of the plugin that shows it, or, when it is not on the chart,
    /// of the one that publishes it.
    pub plugin: String,
    pub quantity: FieldQuantityDto,
    /// The source text the plugin gave ("GFS 0.25° · NOAA").
    pub source: String,
    /// The model run, UTC milliseconds.
    pub run_ms: i64,
    /// The steps of the field, UTC milliseconds.
    pub valid_times: Vec<i64>,
    pub on: bool,
    pub look: FieldLookDto,
    /// The looks the quantity has, the default first.
    pub looks: Vec<FieldLookDto>,
    /// The look has a wash or shading: ask `field_wash_tile`.
    pub wash: bool,
    /// The look has barbs, arrows, lines or numbers: ask
    /// `field_marks_tile`.
    pub marks: bool,
    /// The chart time falls within the field's steps.
    pub in_range_at_chart_time: bool,
    /// The plugin that publishes it was stopped by a fault: the field is
    /// kept, not updated.
    pub stopped: bool,
    /// Changes whenever the layer's data does, even with the same run (a
    /// replace): tiles asked before are of old data. Only compare it.
    pub generation: i64,
}

impl From<dhruva_engine::plugins::field_render::FieldLayerInfo> for FieldLayerDto {
    fn from(l: dhruva_engine::plugins::field_render::FieldLayerInfo) -> Self {
        FieldLayerDto {
            id: l.id,
            plugin: l.shown_by.unwrap_or(l.publisher),
            quantity: l.quantity.into(),
            source: l.source,
            run_ms: l.run_ms,
            valid_times: l.valid_times,
            on: l.on,
            look: l.look.into(),
            looks: l.looks.into_iter().map(Into::into).collect(),
            wash: l.wash,
            marks: l.marks,
            in_range_at_chart_time: l.in_range_at_chart_time,
            stopped: l.stopped,
            // The bits as they are: only compared.
            generation: l.generation as i64,
        }
    }
}

/// The sizes of barbs and arrows, in logical pixels: the app's theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldMarkSizesDto {
    pub staff: f32,
    pub barb: f32,
    pub gap: f32,
    pub pennant: f32,
    pub calm: f32,
    pub line: f32,
    /// Between barbs or arrows on the chart, at a whole zoom.
    pub spacing: f32,
}

/// The sprites of the marks: an atlas PNG and where each one is in it.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldGlyphsDto {
    pub png: Vec<u8>,
    pub symbols: Vec<S52SymbolDto>,
}

/// One field tile: a draw list (colour ids index `field_palette`) or a
/// PNG (RGBA, 256 px).
#[derive(Debug, Clone, PartialEq)]
pub struct FieldTileDto {
    pub png: bool,
    pub bytes: Vec<u8>,
}

/// One step of a legend: from `lo` (in the unit people read: knots, hPa,
/// metres, mm/h) up, drawn in `argb`. A step of a wash also says where it
/// starts on the key's bar, 0 to 1 (every step is as wide there), and the
/// colour the key is drawn over (the mode's deep water).
#[derive(Debug, Clone, PartialEq)]
pub struct FieldLegendBandDto {
    pub lo: f32,
    pub argb: u32,
    /// Only for a wash, drawn as one bar.
    pub at: Option<f32>,
    pub ground: u32,
}

/// The moment the chart shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartTimeDto {
    pub utc_ms: i64,
    /// The chart follows the clock.
    pub is_now: bool,
}

/// What one shown field says at a point, in SI units: wind and current in
/// m/s, pressure in Pa, waves in m, s and degrees true, rain in kg m-2 s-1.
#[derive(Debug, Clone, PartialEq)]
pub struct PointValueDto {
    /// The plugin that publishes the field.
    pub plugin: String,
    pub quantity: FieldQuantityDto,
    /// A vector (wind, current): `a` is u (east) and `b` is v (north).
    /// Otherwise `a` is the value and `b` is 0.
    pub vector: bool,
    pub a: f32,
    pub b: f32,
    pub source: String,
    pub run_ms: i64,
    /// The chart time that was read, UTC milliseconds.
    pub valid_ms: i64,
    /// Hours from the run to `valid_ms`.
    pub step_offset_h: f32,
}

impl From<dhruva_engine::plugins::field_render::PointValue> for PointValueDto {
    fn from(w: dhruva_engine::plugins::field_render::PointValue) -> Self {
        use dhruva_engine::plugins::field_render::FieldNumber as N;
        let (vector, a, b) = match w.value {
            N::Scalar(x) => (false, x, 0.0),
            N::Vector { u, v } => (true, u, v),
        };
        PointValueDto {
            plugin: w.plugin,
            quantity: w.quantity.into(),
            vector,
            a,
            b,
            source: w.source,
            run_ms: w.run_ms,
            valid_ms: w.valid_ms,
            step_offset_h: w.step_offset_h,
        }
    }
}

/// A button a plugin put on the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartButtonDto {
    pub plugin: String,
    pub id: String,
    pub label: Vec<UiCellDto>,
    pub level: PluginLevelDto,
    /// The panel it opens. None: a press goes to the plugin.
    pub opens: Option<String>,
    /// Only shown when mid-chart is outside every field the plugin shows.
    pub outside_only: bool,
}

/// A plugin's button on a tapped place.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceButtonDto {
    pub plugin: String,
    pub command: String,
    pub title: String,
}

/// The row of a plugin's list that a tap on the chart meant.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelPickDto {
    pub plugin: String,
    pub panel: String,
    pub node: String,
    pub row: String,
}

/// The times a plugin's panel is about, UTC milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeSpanDto {
    pub from_ms: i64,
    pub to_ms: i64,
}

/// A place of a plugin's panel that can be dragged on the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginPlaceDto {
    pub plugin: String,
    pub panel: String,
    pub node: String,
    /// The node's own label.
    pub label: String,
    pub at: LatLonDto,
}

/// A plugin's shown data ends before the chart time, or starts after it.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldGapDto {
    pub plugin: String,
    pub plugin_name: String,
    /// Empty: nothing the plugin shows has data at this time.
    pub quantities: Vec<FieldQuantityDto>,
    /// The last time with data, or the first when `before`. UTC ms.
    pub edge_ms: i64,
    pub before: bool,
}

/// The value of a field at the boat or else at mid-chart, in SI units.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldHereDto {
    pub quantity: FieldQuantityDto,
    /// A vector: `a` is u (east) and `b` is v (north). Otherwise `a` is the
    /// value and `b` is 0.
    pub vector: bool,
    pub a: f32,
    pub b: f32,
    /// At the boat; if not, at mid-chart.
    pub at_boat: bool,
}

/// A notice for the banner. `plugin` is empty for one from the plugin
/// system itself.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginNoticeDto {
    pub id: i64,
    pub plugin: String,
    pub plugin_name: String,
    /// At most 80 characters, plain text.
    pub title: String,
    /// At most 300 characters, plain text.
    pub text: String,
    pub level: PluginLevelDto,
    /// Never the alarm sound, whatever it is.
    pub sound: bool,
    /// How many more it raised since the last one shown.
    pub folded: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginEventKind {
    /// `plugin`: a plugin's state changed (read `plugins()`).
    StateChanged,
    /// `plugin`, `panel`: read `plugin_panel`.
    PanelChanged,
    /// `plugin`, `layer`: tiles of this layer changed, or its row did.
    LayerChanged,
    /// `notice`
    Notice,
    /// `req`: the number of a notice that no longer holds.
    NoticeOver,
    /// Read `drafts()`.
    DraftsChanged,
    /// `draft`: a plugin made it right after a person's press, so its sheet
    /// may open at once.
    DraftFromPress,
    /// `draft`: a route a person's press said yes to; call
    /// `save_pressed_draft`. No `draftsChanged` comes with it.
    DraftToSave,
    /// `plugin`, `req`, `title`, `extensions`: show a file picker and
    /// answer with `plugin_file_picked`.
    PickFile,
    /// `names`: ids of plugins that had a call running when the host
    /// ended.
    HostRestarted,
    /// Read `plugin_jobs()`.
    JobsChanged,
    /// Field data came, went or changed, or a field layer was switched:
    /// read `field_layers` and `chart_time_steps`.
    FieldsChanged,
    /// Read `plugin_chart_buttons()`.
    ChartButtonsChanged,
    /// `plugin`, `panel`: it asks for this panel to be opened.
    OpenPanel,
    /// `plugin`: it asks for its open panel to be closed.
    ClosePanel,
}

/// Where a plugin's job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginJobState {
    Waiting,
    Running,
    /// Cancelled, not ended yet.
    Stopping,
    Done,
    Failed,
}

/// A job a person started in a plugin's panel, for its chip on the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginJobDto {
    pub plugin: String,
    pub job: i64,
    /// The panel to open.
    pub panel: Option<String>,
    pub state: PluginJobState,
    /// 0 to 1, if the plugin said.
    pub fraction: Option<f32>,
    /// One line of plain text; may be empty while it runs.
    pub text: String,
    /// It put fields on the chart.
    pub showed: bool,
}

impl From<dhruva_engine::plugins::jobs::JobView> for PluginJobDto {
    fn from(j: dhruva_engine::plugins::jobs::JobView) -> Self {
        use dhruva_engine::plugins::jobs::JobState as S;
        PluginJobDto {
            plugin: j.plugin,
            job: j.job as i64,
            panel: j.panel,
            state: match j.state {
                S::Waiting => PluginJobState::Waiting,
                S::Running => PluginJobState::Running,
                S::Stopping => PluginJobState::Stopping,
                S::Done => PluginJobState::Done,
                S::Failed => PluginJobState::Failed,
            },
            fraction: j.fraction,
            text: j.text,
            showed: j.showed,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginEventDto {
    pub kind: PluginEventKind,
    pub plugin: Option<String>,
    pub panel: Option<String>,
    pub layer: Option<String>,
    pub notice: Option<PluginNoticeDto>,
    pub req: Option<i64>,
    pub title: Option<String>,
    pub extensions: Vec<String>,
    pub names: Vec<String>,
    pub draft: Option<String>,
}

impl From<dhruva_engine::plugins::PluginEvent> for PluginEventDto {
    fn from(e: dhruva_engine::plugins::PluginEvent) -> Self {
        use dhruva_engine::plugins::PluginEvent as E;
        let mut d = PluginEventDto {
            kind: PluginEventKind::DraftsChanged,
            plugin: None,
            panel: None,
            layer: None,
            notice: None,
            req: None,
            title: None,
            extensions: Vec::new(),
            names: Vec::new(),
            draft: None,
        };
        match e {
            E::StateChanged { id } => {
                d.kind = PluginEventKind::StateChanged;
                d.plugin = Some(id);
            }
            E::PanelChanged { id, panel } => {
                d.kind = PluginEventKind::PanelChanged;
                d.plugin = Some(id);
                d.panel = Some(panel);
            }
            E::LayerChanged { id, layer } => {
                d.kind = PluginEventKind::LayerChanged;
                d.plugin = Some(id);
                d.layer = Some(layer);
            }
            E::NoticeOver { id } => {
                d.kind = PluginEventKind::NoticeOver;
                d.req = Some(id as i64);
            }
            E::Notice(n) => {
                d.kind = PluginEventKind::Notice;
                d.notice = Some(PluginNoticeDto {
                    id: n.id as i64,
                    plugin: n.plugin,
                    plugin_name: n.plugin_name,
                    title: n.title,
                    text: n.text,
                    level: n.level.into(),
                    sound: n.sound,
                    folded: n.folded,
                });
            }
            E::DraftsChanged => d.kind = PluginEventKind::DraftsChanged,
            E::DraftFromPress { draft } => {
                d.kind = PluginEventKind::DraftFromPress;
                d.draft = Some(draft.to_string());
            }
            E::DraftToSave { draft } => {
                d.kind = PluginEventKind::DraftToSave;
                d.draft = Some(draft.to_string());
            }
            E::ChartButtonsChanged => d.kind = PluginEventKind::ChartButtonsChanged,
            E::OpenPanel { plugin, panel } => {
                d.kind = PluginEventKind::OpenPanel;
                d.plugin = Some(plugin);
                d.panel = Some(panel);
            }
            E::ClosePanel { plugin } => {
                d.kind = PluginEventKind::ClosePanel;
                d.plugin = Some(plugin);
            }
            E::PickFile {
                plugin,
                req,
                title,
                extensions,
            } => {
                d.kind = PluginEventKind::PickFile;
                d.plugin = Some(plugin);
                d.req = Some(req as i64);
                d.title = Some(title);
                d.extensions = extensions;
            }
            E::JobsChanged => d.kind = PluginEventKind::JobsChanged,
            E::FieldsChanged => d.kind = PluginEventKind::FieldsChanged,
            E::HostRestarted { names } => {
                d.kind = PluginEventKind::HostRestarted;
                d.names = names;
            }
        }
        d
    }
}

// Drafts.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftKindDto {
    Route,
    Marks,
    Track,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DraftPointDto {
    /// Empty for a track point.
    pub name: String,
    pub at: LatLonDto,
    /// A track point's time, when it has one.
    pub time_ms: Option<i64>,
    /// A route point's note (a route draft from a plugin), plain
    /// text.
    pub note: Option<String>,
    /// When the boat is expected at a route point, UTC ms.
    pub eta_ms: Option<i64>,
}

/// A proposal waiting for a yes. The app shows `summary` (the engine wrote
/// it from the data) and the plugin's `note` in quotes, and approves with
/// `hash`: it covers everything shown. The list (`drafts()`) carries no
/// `points`, only `point_count`: a draft may have 10,000 points. The points of
/// one draft come from `draft_points`.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftDto {
    pub id: String,
    /// Plugin id.
    pub plugin: String,
    /// The plugin's name as shown.
    pub source_name: String,
    pub kind: DraftKindDto,
    /// The route's or track's name; none for marks.
    pub name: Option<String>,
    /// Empty in the list; the app fills it from `draft_points`.
    pub points: Vec<DraftPointDto>,
    /// How many points the draft has.
    pub point_count: u32,
    pub summary: String,
    pub note: Option<String>,
    pub created_ms: i64,
    /// 32 bytes.
    pub hash: Vec<u8>,
}

impl From<dhruva_engine::DraftSummary> for DraftDto {
    fn from(d: dhruva_engine::DraftSummary) -> Self {
        use dhruva_engine::DraftKind;
        DraftDto {
            id: d.id.to_string(),
            plugin: d.source.plugin().unwrap_or_default().to_string(),
            source_name: d.source_name,
            kind: match d.kind {
                DraftKind::Route => DraftKindDto::Route,
                DraftKind::Marks => DraftKindDto::Marks,
                DraftKind::Track => DraftKindDto::Track,
            },
            name: d.name,
            points: Vec::new(),
            point_count: u32::try_from(d.point_count).unwrap_or(u32::MAX),
            summary: d.summary,
            note: d.note,
            created_ms: d.created_ms,
            hash: d.hash.to_vec(),
        }
    }
}

/// The points of a draft, as the sheet and the chart show them.
fn draft_points_of(d: dhruva_engine::Draft) -> Vec<DraftPointDto> {
    use dhruva_engine::DraftData;
    match d.data {
        DraftData::NewRoute(r) => r
            .points
            .into_iter()
            .map(|w| DraftPointDto {
                name: w.name,
                at: w.pos.into(),
                time_ms: None,
                note: w.note,
                eta_ms: w.eta.map(|t| t.timestamp_millis()),
            })
            .collect(),
        DraftData::NewMarks(marks) => marks
            .into_iter()
            .map(|w| DraftPointDto {
                name: w.name,
                at: w.pos.into(),
                time_ms: None,
                note: None,
                eta_ms: None,
            })
            .collect(),
        DraftData::NewTrack(t) => t
            .points
            .into_iter()
            .map(|p| DraftPointDto {
                name: String::new(),
                at: p.pos.into(),
                time_ms: p.time.map(|t| t.timestamp_millis()),
                note: None,
                eta_ms: None,
            })
            .collect(),
    }
}

fn hash_of_draft(h: Vec<u8>) -> Result<[u8; 32], BridgeError> {
    <[u8; 32]>::try_from(h)
        .map_err(|h| invalid(format!("a draft hash is 32 bytes, not {}", h.len())))
}

// The pool that runs plugin tiles.

type TileJob = Box<dyn FnOnce() + Send + 'static>;

/// Two threads of our own and a short queue. Plugin tile work may wait for
/// a plugin layer; it must never occupy flutter_rust_bridge's shared pool,
/// which chart tiles use.
struct PluginTilePool {
    queue: Option<std::sync::mpsc::SyncSender<TileJob>>,
}

impl PluginTilePool {
    fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::sync_channel::<TileJob>(PLUGIN_TILE_QUEUE);
        let rx = Arc::new(std::sync::Mutex::new(rx));
        let mut started = 0;
        for n in 0..PLUGIN_TILE_WORKERS {
            let rx = rx.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("dhruva-plugin-tile-{n}"))
                .spawn(move || {
                    loop {
                        // The guard is gone before the job runs.
                        let job = match rx.lock() {
                            Ok(r) => r.recv(),
                            Err(_) => return,
                        };
                        let Ok(job) = job else { return };
                        // A job that panics does not take its thread along.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    }
                });
            if spawned.is_ok() {
                started += 1;
            }
        }
        PluginTilePool {
            // No thread, no pool: every tile is "not available".
            queue: (started > 0).then_some(tx),
        }
    }

    fn submit(&self, job: TileJob) -> Result<(), BridgeError> {
        let Some(q) = &self.queue else {
            return Err(invalid("plugin layers are not available".into()));
        };
        q.try_send(job).map_err(|e| match e {
            std::sync::mpsc::TrySendError::Full(_) => invalid("plugin layers are busy".into()),
            std::sync::mpsc::TrySendError::Disconnected(_) => {
                invalid("plugin layers are not available".into())
            }
        })
    }
}

type TileAnswer = Result<Option<Vec<u8>>, BridgeError>;

impl DhruvaEngine {
    /// Queue one plugin tile on the plugin pool. `before` runs on the pool
    /// thread first (tests hold the thread with it). A full queue is an
    /// error, never an empty answer.
    #[allow(clippy::too_many_arguments)]
    fn start_plugin_tile(
        &self,
        plugin: String,
        layer: String,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        before: impl FnOnce() + Send + 'static,
    ) -> Result<futures_channel::oneshot::Receiver<TileAnswer>, BridgeError> {
        let (tx, rx) = futures_channel::oneshot::channel();
        let engine = self.engine.clone();
        self.tiles.submit(Box::new(move || {
            before();
            let answer: TileAnswer = engine
                .plugin_layer_tile(&plugin, &layer, z, x, y, px_per_mm)
                .map(|o| o.map(|b| b.as_ref().clone()))
                .map_err(Into::into);
            let _ = tx.send(answer);
        }))?;
        Ok(rx)
    }
}

type FieldTileAnswer = Result<Option<FieldTileDto>, BridgeError>;

impl DhruvaEngine {
    /// Queue one field tile on the plugin pool. A full queue is an error,
    /// never an empty answer.
    #[allow(clippy::too_many_arguments)]
    fn start_field_tile(
        &self,
        layer: String,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        mode: ColourMode,
        time_ms: i64,
        wash: bool,
    ) -> Result<futures_channel::oneshot::Receiver<FieldTileAnswer>, BridgeError> {
        let (tx, rx) = futures_channel::oneshot::channel();
        let engine = self.engine.clone();
        self.tiles.submit(Box::new(move || {
            use dhruva_engine::plugins::field_render::FieldTile;
            let tile = if wash {
                engine.field_wash_tile(&layer, z, x, y, px_per_mm, mode, time_ms)
            } else {
                engine.field_marks_tile(&layer, z, x, y, px_per_mm, mode, time_ms)
            };
            let answer: FieldTileAnswer = tile
                .map(|o| {
                    o.map(|t| match t {
                        FieldTile::DrawList(b) => FieldTileDto {
                            png: false,
                            bytes: b.as_ref().clone(),
                        },
                        FieldTile::Png(b) => FieldTileDto {
                            png: true,
                            bytes: b.as_ref().clone(),
                        },
                    })
                })
                .map_err(Into::into);
            let _ = tx.send(answer);
        }))?;
        Ok(rx)
    }
}

// The plugin calls.

impl DhruvaEngine {
    /// Every installed plugin. Reads their manifests and measures their
    /// data folders, so it is async.
    pub fn plugins(&self) -> Result<Vec<PluginInfoDto>, BridgeError> {
        Ok(self.engine.plugins().into_iter().map(Into::into).collect())
    }

    /// Why plugins are off as a whole (no host, a bad plugin database, a
    /// phone that cannot run plugins), if they are.
    #[frb(sync)]
    pub fn plugins_off_reason(&self) -> Option<String> {
        self.engine.plugins_off_reason()
    }

    /// Check a package (the bytes of a `.dhruvaplugin` file) and describe
    /// it for the install screen. The bytes wait in a file under the data
    /// folder until `plugin_install`, or until the offer runs out (10
    /// minutes). A package that is not one is `badFile`, its message says
    /// why.
    pub fn plugin_inspect(&self, package: Vec<u8>) -> Result<InstallOfferDto, BridgeError> {
        if package.len() > dhruva_engine::plugins::package::MAX_PACKAGE_BYTES {
            return Err(BridgeError {
                kind: BridgeErrorKind::BadFile,
                message: "The package is too big".into(),
            });
        }
        let dir = self.data_dir.join(PLUGIN_STAGING);
        std::fs::create_dir_all(&dir).map_err(|e| BridgeError {
            kind: BridgeErrorKind::BadFile,
            message: format!("cannot keep the package: {e}"),
        })?;
        sweep_staging(&dir);
        let path = dir.join(format!("{}.dhruvaplugin", Uuid::new_v4()));
        std::fs::write(&path, &package).map_err(|e| {
            let _ = std::fs::remove_file(&path);
            BridgeError {
                kind: BridgeErrorKind::BadFile,
                message: format!("cannot keep the package: {e}"),
            }
        })?;
        drop(package);
        match self.engine.plugin_inspect(&path) {
            Ok(offer) => {
                // The engine copies the file when the offer is installed:
                // keep it until then.
                let mut staged = self.staged.lock().unwrap_or_else(|e| e.into_inner());
                staged.retain(|_, p| p.exists());
                staged.insert(offer.token as i64, path);
                Ok(offer.into())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e.into())
            }
        }
    }
}

/// Remove staged packages that no offer can use any more.
fn sweep_staging(dir: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for e in rd.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age.as_secs() > PLUGIN_STAGING_LIFE_S);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

impl DhruvaEngine {
    /// Install or update what `plugin_inspect` offered. `turn_on`: start it
    /// at once. A package signed by a different author than the installed
    /// one installs only with `accept_new_key` (the install screen has
    /// shown the warning). A version that is not newer never installs.
    pub fn plugin_install(
        &self,
        token: i64,
        turn_on: bool,
        accept_new_key: bool,
    ) -> Result<(), BridgeError> {
        let result = self
            .engine
            .plugin_install(token as u64, turn_on, accept_new_key);
        // The engine took what it needed, or the offer is gone.
        let file = self
            .staged
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&token);
        if let Some(f) = file {
            let _ = std::fs::remove_file(f);
        }
        Ok(result?)
    }

    /// Delete a plugin, its settings, its files and its compiled code.
    pub fn plugin_remove(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.plugin_remove(&id)?)
    }

    /// Turn one plugin on or off.
    pub fn plugin_set_on(&self, id: String, on: bool) -> Result<(), BridgeError> {
        Ok(self.engine.plugin_set_on(&id, on)?)
    }

    /// Turn a plugin on again after strikes or a safe start.
    pub fn plugin_turn_on(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.plugin_turn_on(&id)?)
    }

    /// The master switch: off, no plugin runs.
    pub fn plugins_set_master(&self, on: bool) {
        self.engine.plugins_set_master(on);
    }

    /// Whether the master switch is on. Reads the plugin database, so it
    /// is async.
    pub fn plugins_master_on(&self) -> bool {
        self.engine.plugins_master_on()
    }

    /// Whether "Plugins may use the internet" is on. Reads the plugin
    /// database, so it is async.
    pub fn plugins_internet_on(&self) -> bool {
        self.engine.plugins_internet_on()
    }

    /// "Plugins may use the internet". Off, every plugin request and
    /// download under way stops.
    pub fn plugins_set_internet(&self, on: bool) -> Result<(), BridgeError> {
        Ok(self.engine.plugins_set_internet(on)?)
    }

    /// Take a permission from a plugin, or give it back.
    pub fn plugin_revoke(
        &self,
        id: String,
        permission: PermissionDto,
        revoked: bool,
    ) -> Result<(), BridgeError> {
        Ok(self.engine.plugin_revoke(&id, permission.into(), revoked)?)
    }

    /// Mute (or not) the sound of one plugin's notices.
    pub fn plugin_mute_notices(&self, id: String, muted: bool) -> Result<(), BridgeError> {
        Ok(self.engine.plugin_mute_notices(&id, muted)?)
    }

    /// The settings page a running plugin described (a JSON schema), if it
    /// has one.
    #[frb(sync)]
    pub fn plugin_settings_schema(&self, id: String) -> Option<String> {
        self.engine.plugin_settings_schema(&id)
    }

    /// The plugin's saved settings as JSON; what was never saved shows the
    /// defaults of its page. Reads the plugin database, so it is async.
    pub fn plugin_settings(&self, id: String) -> Result<String, BridgeError> {
        Ok(self.engine.plugin_settings(&id)?)
    }

    /// Save a plugin's settings (JSON). The engine checks them against the
    /// plugin's page and tells the plugin.
    pub fn plugin_set_settings(&self, id: String, json: String) -> Result<(), BridgeError> {
        Ok(self.engine.plugin_set_settings(&id, &json)?)
    }

    /// The current tree of one of a plugin's panels (ask when a
    /// `panelChanged` event comes), or none.
    #[frb(sync)]
    pub fn plugin_panel(&self, id: String, panel: String) -> Option<UiNodeDto> {
        self.engine
            .plugin_panel(&id, &panel)
            .map(|n| ui_node_dto(&n))
    }

    /// The panels the running plugins offer, for the Menu. In memory, so it
    /// is sync.
    #[frb(sync)]
    pub fn plugin_panels(&self) -> Vec<PluginPanelInfoDto> {
        let mut out: Vec<PluginPanelInfoDto> = self
            .engine
            .plugin_panel_list()
            .into_iter()
            .map(|(plugin, panel, title, menu)| PluginPanelInfoDto {
                plugin,
                panel,
                title,
                menu,
                stopped: None,
            })
            .collect();
        out.extend(self.engine.plugin_stopped_panels().into_iter().map(|p| {
            let (state, reason) = plugin_state_dto(p.state);
            PluginPanelInfoDto {
                plugin: p.plugin,
                panel: p.panel,
                title: p.title,
                menu: true,
                stopped: Some(PluginStoppedDto {
                    state,
                    reason,
                    low_storage: p.low_storage,
                }),
            }
        }));
        out.sort_by(|a, b| (&a.plugin, &a.panel).cmp(&(&b.plugin, &b.panel)));
        out
    }

    /// A person acted in a panel. It reaches the plugin as a call, one at a
    /// time. Refused (`invalidInput`, `notFound`) if the plugin is not
    /// running, the panel or widget is not there, the action does not fit
    /// the widget, or the plugin has too many waiting.
    pub fn plugin_ui(
        &self,
        id: String,
        panel: String,
        node: String,
        action: UiActionDto,
    ) -> Result<(), BridgeError> {
        let action = proto::UiAction::try_from(action)?;
        Ok(self.engine.plugin_ui(&id, &panel, &node, action)?)
    }

    /// A person pressed a panel button with the hint `saves` = `route`;
    /// `label` is what the app showed on it. Refused as `plugin_ui` is.
    pub fn plugin_press_save(
        &self,
        plugin: String,
        panel: String,
        node: String,
        label: String,
    ) -> Result<(), BridgeError> {
        Ok(self
            .engine
            .plugin_press_save(&plugin, &panel, &node, &label)?)
    }

    /// Every plugin layer, for the rows under Layers. Reads the plugin
    /// database, so it is async.
    pub fn plugin_layers(&self) -> Result<Vec<PluginLayerInfoDto>, BridgeError> {
        Ok(self
            .engine
            .plugin_layers()
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// One tile of a plugin layer as a draw list whose colour ids index
    /// `plugin_palette`; none when the tile has nothing, the layer is off,
    /// or drawing it took too long. Async, and it never uses the shared
    /// bridge pool chart tiles use: the work runs on a pool of two threads
    /// of its own. When that pool is busy this fails with `invalidInput`
    /// ("plugin layers are busy"): ask again, do not keep it as an empty
    /// tile.
    pub async fn plugin_layer_tile(
        &self,
        plugin: String,
        layer: String,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
    ) -> Result<Option<Vec<u8>>, BridgeError> {
        let rx = self.start_plugin_tile(plugin, layer, z, x, y, px_per_mm, || {})?;
        rx.await
            .map_err(|_| invalid("plugin layers stopped".into()))?
    }

    /// The colour of each plugin colour id in `mode`: 16 roles, RGBA, 4
    /// bytes each. Night is red on black.
    #[frb(sync)]
    pub fn plugin_palette(&self, mode: ColourModeDto) -> Vec<u8> {
        self.engine.plugin_palette(mode.into())
    }

    /// Tell the plugin system which colour mode the app shows (plugin
    /// layers cap their fills by it). Call at start and at every change.
    #[frb(sync)]
    pub fn plugin_set_colour_mode(&self, mode: ColourModeDto) {
        self.engine.plugin_set_colour_mode(match mode {
            ColourModeDto::Day => proto::ColourModeKind::Day,
            ColourModeDto::Dusk => proto::ColourModeKind::Dusk,
            ColourModeDto::Night => proto::ColourModeKind::Night,
        });
    }

    /// The row of a plugin layer under Layers: on or off, and how opaque (0.1
    /// to 1.0).
    pub fn set_plugin_layer(
        &self,
        plugin: String,
        layer: String,
        on: bool,
        opacity: f32,
    ) -> Result<(), BridgeError> {
        Ok(self.engine.set_plugin_layer(&plugin, &layer, on, opacity)?)
    }

    /// The field layers, for the rows under Layers.
    pub fn field_layers(&self) -> Vec<FieldLayerDto> {
        self.engine
            .field_layers()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The wash of a field layer's tile at `time_ms`, UTC milliseconds
    /// (pass the chart time the tile is shown for: it is drawn at exactly
    /// that time, even if the chart time moved on while it was made): a
    /// PNG; none when the layer is off or has no wash, `time_ms` is outside
    /// its steps or the tile has nothing. Runs on the plugin tile pool; when
    /// that is busy this fails with `invalidInput` ("plugin layers are
    /// busy"): ask again.
    #[allow(clippy::too_many_arguments)]
    pub async fn field_wash_tile(
        &self,
        layer: String,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        mode: ColourModeDto,
        time_ms: i64,
    ) -> Result<Option<FieldTileDto>, BridgeError> {
        let rx = self.start_field_tile(layer, z, x, y, px_per_mm, mode.into(), time_ms, true)?;
        rx.await
            .map_err(|_| invalid("plugin layers stopped".into()))?
    }

    /// The marks of a field layer's tile, a draw list, as `field_wash_tile`.
    #[allow(clippy::too_many_arguments)]
    pub async fn field_marks_tile(
        &self,
        layer: String,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        mode: ColourModeDto,
        time_ms: i64,
    ) -> Result<Option<FieldTileDto>, BridgeError> {
        let rx = self.start_field_tile(layer, z, x, y, px_per_mm, mode.into(), time_ms, false)?;
        rx.await
            .map_err(|_| invalid("plugin layers stopped".into()))?
    }

    /// The colours of the marks' draw lists in `mode`, RGBA.
    #[frb(sync)]
    pub fn field_palette(&self, mode: ColourModeDto) -> Vec<u8> {
        self.engine.field_palette(mode.into())
    }

    /// Tell the engine the sizes of the marks. Call before asking for tiles
    /// or sprites, and at every change.
    #[frb(sync)]
    pub fn set_field_mark_sizes(&self, sizes: FieldMarkSizesDto) {
        use dhruva_engine::plugins::field_render::glyphs::MarkSizes;
        self.engine.set_field_mark_sizes(MarkSizes {
            staff: sizes.staff,
            barb: sizes.barb,
            gap: sizes.gap,
            pennant: sizes.pennant,
            calm: sizes.calm,
            line: sizes.line,
            spacing: sizes.spacing,
        });
    }

    /// The sprites of the marks in `mode`, `scale` pixels to a logical one.
    /// `px_per_mm` is the density the tiles are asked with.
    #[frb(sync)]
    pub fn field_glyphs(&self, mode: ColourModeDto, scale: f32, px_per_mm: f32) -> FieldGlyphsDto {
        let atlas = self.engine.field_glyphs(mode.into(), scale);
        let k = scale.clamp(0.5, 4.0) * px_per_mm.clamp(0.5, 50.0);
        FieldGlyphsDto {
            png: atlas.0.clone(),
            symbols: atlas
                .1
                .iter()
                .map(|s| S52SymbolDto {
                    id: s.id,
                    x: s.x,
                    y: s.y,
                    w: s.w,
                    h: s.h,
                    pivot_x: s.pivot_x,
                    pivot_y: s.pivot_y,
                    width_mm: f32::from(s.w) / k,
                    height_mm: f32::from(s.h) / k,
                })
                .collect(),
        }
    }

    /// The colour steps of a shaded field layer in `mode`, in the unit
    /// people read (knots, hPa, metres, mm/h). Empty for a layer that has
    /// no shading.
    pub fn field_legend(&self, layer: String, mode: ColourModeDto) -> Vec<FieldLegendBandDto> {
        use dhruva_engine::plugins::field_render::{ramps, wash};
        let Some(info) = self
            .engine
            .field_layers()
            .into_iter()
            .find(|l| l.id == layer)
        else {
            return Vec::new();
        };
        let mode: ColourMode = mode.into();
        let argb = |c: [u8; 4]| {
            (u32::from(c[3]) << 24)
                | (u32::from(c[0]) << 16)
                | (u32::from(c[1]) << 8)
                | u32::from(c[2])
        };
        if let Some(w) = wash::wash(info.quantity, mode) {
            let ground = argb(self.engine.deep_water_colour(mode));
            return (0..w.at.len())
                .map(|i| FieldLegendBandDto {
                    lo: w.at[i],
                    argb: argb(w.step(i)),
                    at: Some(i as f32 / w.at.len() as f32),
                    ground,
                })
                .collect();
        }
        let Some(ramp) = ramps::ramp(info.quantity, mode) else {
            return Vec::new();
        };
        let palette = self.engine.plugin_palette(mode);
        ramp.bands
            .iter()
            .filter_map(|b| {
                let at = b.colour as usize * 4;
                let c = palette.get(at..at + 4)?;
                Some(FieldLegendBandDto {
                    lo: b.lo,
                    argb: argb([c[0], c[1], c[2], c[3]]),
                    at: None,
                    ground: 0,
                })
            })
            .collect()
    }

    /// The moment the chart shows. Without plugins it is always now.
    #[frb(sync)]
    pub fn chart_time(&self) -> ChartTimeDto {
        let t = self.engine.chart_time();
        ChartTimeDto {
            utc_ms: t.utc_ms,
            is_now: t.is_now,
        }
    }

    /// Move the chart time to `utc_ms`, or back to now with none. With no
    /// plugin system this does nothing: read `chart_time` for what holds.
    #[frb(sync)]
    pub fn set_chart_time(&self, utc_ms: Option<i64>) {
        self.engine.set_chart_time(utc_ms);
    }

    /// The steps of the time bar: the data steps of the layers that
    /// are on, sorted, no repeats.
    pub fn chart_time_steps(&self) -> Vec<i64> {
        self.engine.chart_time_steps()
    }

    /// What the shown fields say at a point and the chart time, in SI units,
    /// in the order the sailing set is read.
    pub fn fields_at(&self, lat_deg: f64, lon_deg: f64) -> Vec<PointValueDto> {
        self.engine
            .fields_at(lat_deg, lon_deg)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The buttons plugins put on the chart, in the order to show them.
    #[frb(sync)]
    pub fn plugin_chart_buttons(&self) -> Vec<ChartButtonDto> {
        self.engine
            .plugin_chart_buttons()
            .into_iter()
            .map(|b| ChartButtonDto {
                plugin: b.plugin,
                id: b.id,
                label: b.label.iter().map(cell_dto).collect(),
                level: b.level.into(),
                opens: b.opens,
                outside_only: b.outside_only,
            })
            .collect()
    }

    /// A person pressed a button on the chart.
    pub fn plugin_press_chart_button(&self, plugin: String, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.plugin_press_chart_button(&plugin, &id)?)
    }

    /// The buttons plugins have on a tapped place, in the order to show them.
    #[frb(sync)]
    pub fn plugin_place_buttons(&self) -> Vec<PlaceButtonDto> {
        self.engine
            .plugin_place_buttons()
            .into_iter()
            .map(|b| PlaceButtonDto {
                plugin: b.plugin,
                command: b.command,
                title: b.title,
            })
            .collect()
    }

    /// A person pressed such a button, at `at` (`name`: the mark's, if they
    /// tapped one).
    pub fn plugin_press_place(
        &self,
        plugin: String,
        command: String,
        at: LatLonDto,
        name: Option<String>,
    ) -> Result<(), BridgeError> {
        Ok(self
            .engine
            .plugin_press_place(&plugin, &command, at.into(), name)?)
    }

    /// The box round what `plugin` has drawn in `layer`; `west > east`
    /// crosses 180 degrees. None for a layer that is empty, unknown,
    /// switched off or not drawn.
    #[frb(sync)]
    pub fn plugin_layer_bounds(&self, plugin: String, layer: String) -> Option<BoundsDto> {
        self.engine
            .plugin_layer_bounds(&plugin, &layer)
            .map(Into::into)
    }

    /// The row of a plugin's list that a tap at `at` means: the nearest
    /// feature of the layer the list names, within `radius_px` at `zoom`.
    pub fn plugin_pick_at(&self, at: LatLonDto, zoom: f64, radius_px: f64) -> Option<PanelPickDto> {
        self.engine
            .plugin_pick_at(at.into(), zoom, radius_px)
            .map(|p| PanelPickDto {
                plugin: p.plugin,
                panel: p.panel,
                node: p.node,
                row: p.row,
            })
    }

    /// The times a panel is about, by which the time bar runs while it is
    /// open. In memory, so it is sync.
    #[frb(sync)]
    pub fn plugin_time_span(&self, plugin: String, panel: String) -> Option<TimeSpanDto> {
        self.engine
            .plugin_time_span(&plugin, &panel)
            .map(|(from_ms, to_ms)| TimeSpanDto { from_ms, to_ms })
    }

    /// The chart time that a tap at `at` means: when the point of the
    /// panel's timed layer near it, within `radius_px` at `zoom`, is shown.
    /// The way between two points whose ranges follow on counts as the
    /// nearer one's.
    pub fn plugin_time_near(
        &self,
        plugin: String,
        panel: String,
        at: LatLonDto,
        zoom: f64,
        radius_px: f64,
    ) -> Option<i64> {
        self.engine
            .plugin_time_near(&plugin, &panel, at.into(), zoom, radius_px)
    }

    /// The places of plugin panels that can be dragged on the chart: those
    /// of a layer that is drawn. Reads the plugin database.
    pub fn plugin_places(&self) -> Vec<PluginPlaceDto> {
        self.engine
            .plugin_places()
            .into_iter()
            .map(|p| PluginPlaceDto {
                plugin: p.plugin,
                panel: p.panel,
                node: p.node,
                label: p.label,
                at: LatLonDto {
                    lat: p.at.lat,
                    lon: p.at.lon,
                },
            })
            .collect()
    }

    /// The value of the first of `field_ids` that has data, at the boat or
    /// else at mid-chart, at the chart time. For the cells of `plugin`.
    pub fn field_here(
        &self,
        plugin: String,
        field_ids: Vec<String>,
        boat: Option<LatLonDto>,
        mid: LatLonDto,
    ) -> Option<FieldHereDto> {
        use dhruva_engine::plugins::field_render::FieldNumber as N;
        let at = |p: LatLonDto| LatLon {
            lat: p.lat,
            lon: p.lon,
        };
        let h = self
            .engine
            .field_here(&plugin, &field_ids, boat.map(at), at(mid))?;
        let (vector, a, b) = match h.value {
            N::Scalar(x) => (false, x, 0.0),
            N::Vector { u, v } => (true, u, v),
        };
        Some(FieldHereDto {
            quantity: h.quantity.into(),
            vector,
            a,
            b,
            at_boat: h.at_boat,
        })
    }

    /// The person's one switch for a plugin's fields, layers and buttons.
    #[frb(sync)]
    pub fn plugin_shown(&self, plugin: String) -> bool {
        self.engine.plugin_shown(&plugin)
    }

    pub fn set_plugin_shown(&self, plugin: String, on: bool) -> Result<(), BridgeError> {
        Ok(self.engine.set_plugin_shown(&plugin, on)?)
    }

    /// Which plugin's panel the person has open (`None`: none).
    #[frb(sync)]
    pub fn set_open_plugin_panel(&self, plugin: Option<String>) {
        self.engine.set_open_plugin_panel(plugin.as_deref());
    }

    /// Whether what a plugin draws is on the chart now.
    #[frb(sync)]
    pub fn plugin_on_chart(&self, plugin: String) -> bool {
        self.engine.plugin_on_chart(&plugin)
    }

    /// Whether a plugin's drawing goes with its panel: it is drawn while
    /// the panel is open, and has no switch of its own.
    #[frb(sync)]
    pub fn plugin_goes_with_panel(&self, plugin: String) -> bool {
        self.engine.plugin_goes_with_panel(&plugin)
    }

    /// The plugins whose shown fields have no data at `time_ms` for a place
    /// (the middle of the chart).
    #[frb(sync)]
    pub fn field_gaps(&self, lat: f64, lon: f64, time_ms: i64) -> Vec<FieldGapDto> {
        self.engine
            .field_gaps(lat, lon, time_ms)
            .into_iter()
            .map(|g| {
                let mut quantities: Vec<FieldQuantityDto> = Vec::new();
                for q in g.quantities {
                    let q = q.into();
                    if !quantities.contains(&q) {
                        quantities.push(q);
                    }
                }
                FieldGapDto {
                    plugin: g.plugin,
                    plugin_name: g.plugin_name,
                    quantities,
                    edge_ms: g.edge_ms,
                    before: g.before,
                }
            })
            .collect()
    }

    /// The boxes of the fields a plugin has on the chart.
    #[frb(sync)]
    pub fn shown_areas(&self, plugin: String) -> Vec<GeoBoxDto> {
        self.engine
            .shown_areas(&plugin)
            .into_iter()
            .map(|b| GeoBoxDto {
                south: b.south_deg,
                west: b.west_deg,
                north: b.north_deg,
                east: b.east_deg,
            })
            .collect()
    }

    /// Whether anything `plugin` draws touches the view, or it draws
    /// nothing. `west` to `east` run eastwards and may pass 180. A quick
    /// read, for every move of the chart.
    #[frb(sync)]
    pub fn plugin_in_view(
        &self,
        plugin: String,
        west: f64,
        south: f64,
        east: f64,
        north: f64,
    ) -> bool {
        self.engine
            .plugin_in_view(&plugin, west, south, east, north)
    }

    /// The drafts waiting for a yes, newest first, without their points
    /// (`point_count` says how many). A quick read, so it stays sync.
    #[frb(sync)]
    pub fn drafts(&self) -> Vec<DraftDto> {
        self.engine
            .draft_summaries()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The points of one waiting draft, for its sheet and the chart. Async:
    /// a draft can have 10,000 points. Empty if the draft is gone.
    pub fn draft_points(&self, id: String) -> Result<Vec<DraftPointDto>, BridgeError> {
        Ok(self
            .engine
            .draft(parse_id(&id)?)
            .map(draft_points_of)
            .unwrap_or_default())
    }

    /// Apply a draft, as the person's own tap would. `hash` is the one of
    /// the draft they saw: if the draft changed since, this fails.
    pub fn approve_draft(&self, id: String, hash: Vec<u8>) -> Result<(), BridgeError> {
        let hash = hash_of_draft(hash)?;
        Ok(self.engine.approve_draft(parse_id(&id)?, hash)?)
    }

    /// Save the route of a `draftToSave` event. If it fails the draft waits
    /// in `drafts()` for the person's approval.
    pub fn save_pressed_draft(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.save_pressed_draft(parse_id(&id)?)?)
    }

    /// Take back the last route `save_pressed_draft` saved. Refused
    /// (`invalidInput`) if it is followed or was changed.
    pub fn undo_saved_draft(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.undo_saved_draft(parse_id(&id)?)?)
    }

    #[frb(sync)]
    pub fn dismiss_draft(&self, id: String) -> Result<(), BridgeError> {
        Ok(self.engine.dismiss_draft(parse_id(&id)?)?)
    }

    /// The person picked a file for a plugin that asked (`pickFile`,
    /// `req`), or cancelled (`path` none). Opens the file, so it is async.
    pub fn plugin_file_picked(&self, req: i64, path: Option<String>) {
        self.engine
            .plugin_file_picked(req as u64, path.map(PathBuf::from));
    }

    /// Stop a plugin's running job.
    #[frb(sync)]
    pub fn plugin_cancel_job(&self, id: String, job: i64) {
        self.engine.plugin_cancel_job(&id, job as u64);
    }

    /// The jobs people started in plugin panels, at most one a plugin: those
    /// that wait or run first, then the newest.
    #[frb(sync)]
    pub fn plugin_jobs(&self) -> Vec<PluginJobDto> {
        self.engine
            .plugin_jobs()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// The person is done with a job that ended: it leaves `plugin_jobs`.
    #[frb(sync)]
    pub fn plugin_dismiss_job(&self, id: String, job: i64) {
        self.engine.plugin_dismiss_job(&id, job as u64);
    }

    /// The app is in front (true) or in the background. In the background
    /// plugins are paused and none of it counts as a fault.
    #[frb(sync)]
    pub fn set_foreground(&self, fg: bool) {
        self.engine.set_foreground(fg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_engine::{CauseState, MobActive};

    #[test]
    fn a_saved_hand_time_that_is_no_time_has_passed() {
        let hand = |ends_ms| {
            HandColour::from(HandColourDto {
                mode: ColourModeDto::Night,
                ends_ms,
            })
            .ends
        };
        assert_eq!(hand(Some(i64::MAX)), Some(DateTime::<Utc>::MIN_UTC));
        assert_eq!(hand(None), None);
        assert_eq!(hand(Some(0)), DateTime::from_timestamp_millis(0));
    }

    fn waypoint(name: &str, lat: f64) -> dhruva_engine::model::Waypoint {
        dhruva_engine::model::Waypoint {
            id: Uuid::new_v4(),
            name: name.into(),
            pos: dhruva_core::LatLon { lat, lon: 1.0 },
            sym: None,
            note: Some("a note".into()),
            created: None,
            eta: DateTime::from_timestamp_millis(1_800_000_000_000),
        }
    }

    #[test]
    fn the_draft_list_carries_a_count_and_no_points() {
        let d = dhruva_engine::Draft {
            id: Uuid::new_v4(),
            source: dhruva_engine::DraftSource::Plugin("org.example.rings".into()),
            source_name: "Rings".into(),
            data: dhruva_engine::DraftData::NewRoute(dhruva_engine::model::Route {
                id: Uuid::new_v4(),
                name: "Passage".into(),
                points: (0..5).map(|i| waypoint("p", f64::from(i))).collect(),
            }),
            note: Some("fair wind".into()),
            summary: "New route".into(),
            created_ms: 7,
            hash: [9; 32],
        };
        let summary = dhruva_engine::DraftSummary::from(&d);
        let dto = DraftDto::from(summary);
        assert!(dto.points.is_empty(), "the list has no points");
        assert_eq!(dto.point_count, 5);
        assert_eq!(dto.kind, DraftKindDto::Route);
        assert_eq!(dto.name.as_deref(), Some("Passage"));
        assert_eq!(dto.plugin, "org.example.rings");
        assert_eq!(
            (dto.hash.len(), dto.note.as_deref()),
            (32, Some("fair wind"))
        );
        // The points of the one draft come separately, with their notes and times.
        let points = draft_points_of(d);
        assert_eq!(points.len(), 5);
        assert_eq!(points[2].at.lat, 2.0);
        assert_eq!(points[2].note.as_deref(), Some("a note"));
        assert_eq!(points[2].eta_ms, Some(1_800_000_000_000));
    }

    #[test]
    fn chart_info_dto_maps_cm93_kind() {
        let info = ChartInfo {
            path: "/charts/cm93".into(),
            name: "CM93: cm93".into(),
            kind: ChartKind::Cm93,
            bounds: dhruva_core::Bounds {
                south: -80.0,
                west: -180.0,
                north: 80.0,
                east: 180.0,
            },
            scale: u32::MAX - 1,
        };
        assert_eq!(ChartInfoDto::from(info).kind, ChartKindDto::Cm93);
    }

    #[test]
    fn adjusted_areas_only_for_cm93() {
        for k in [
            ChartKind::Bsb,
            ChartKind::MbTiles,
            ChartKind::Basemap,
            ChartKind::Enc,
        ] {
            assert_eq!(adjusted_areas_of(k, || panic!("asked for {k:?}")), 0);
        }
        assert_eq!(adjusted_areas_of(ChartKind::Cm93, || 3), 3);
    }

    #[test]
    fn cm93_area_wgs_shift_splits_and_none_stays_none() {
        let mut a = Cm93AreaInfo {
            key: "s|1".into(),
            label: "D 1".into(),
            scale: 100_000,
            year: 2015,
            east_m: 1.0,
            north_m: -2.0,
            wgs_shift_m: Some((4.0, -5.0)),
        };
        let d = Cm93AreaDto::from(a.clone());
        assert_eq!((d.wgs_east_m, d.wgs_north_m), (Some(4.0), Some(-5.0)));
        a.wgs_shift_m = None;
        let d = Cm93AreaDto::from(a);
        assert_eq!((d.wgs_east_m, d.wgs_north_m), (None, None));
    }

    #[test]
    fn unknown_poor_accuracy_is_none() {
        for a in [f64::MAX, f64::INFINITY, f64::NAN] {
            let d = AnchorStateDto::from(AnchorState::PoorAccuracy {
                accuracy_m: a,
                distance_m: None,
                bearing_deg: None,
            });
            assert_eq!(d.kind, AnchorStateKind::PoorAccuracy);
            assert!(d.is_alarm);
            assert_eq!(d.accuracy_m, None, "{a}");
        }
        let d = AnchorStateDto::from(AnchorState::NotOnThisDevice);
        assert_eq!(d.kind, AnchorStateKind::NotOnThisDevice);
        assert!(d.is_alarm);
        let d = AnchorStateDto::from(AnchorState::PoorAccuracy {
            accuracy_m: 45.0,
            distance_m: Some(30.0),
            bearing_deg: Some(10.0),
        });
        assert_eq!(d.accuracy_m, Some(45.0));
        assert_eq!((d.distance_m, d.bearing_deg), (Some(30.0), Some(10.0)));
    }

    #[test]
    fn anchor_alarms_carry_the_distance_and_bearing_to_show() {
        let d = AnchorStateDto::from(AnchorState::Dragging {
            distance_m: 80.0,
            bearing_deg: 45.0,
        });
        assert_eq!((d.distance_m, d.bearing_deg), (Some(80.0), Some(45.0)));
        let d = AnchorStateDto::from(AnchorState::GpsLost {
            since: Utc::now(),
            distance_m: Some(20.0),
            bearing_deg: Some(90.0),
        });
        assert_eq!((d.distance_m, d.bearing_deg), (Some(20.0), Some(90.0)));
        let d = AnchorStateDto::from(AnchorState::GpsLost {
            since: Utc::now(),
            distance_m: None,
            bearing_deg: None,
        });
        assert_eq!((d.distance_m, d.bearing_deg), (None, None));
    }

    #[test]
    fn events_thread_that_cannot_start_is_an_error() {
        let (_tx, rx) = std::sync::mpsc::channel();
        // No system can give a thread this much stack.
        let builder = std::thread::Builder::new().stack_size(1 << 60);
        let r = forward_events(builder, rx, |_| true);
        assert!(r.is_err());
    }

    #[test]
    fn events_are_forwarded() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        forward_events(std::thread::Builder::new(), rx, move |e| {
            out_tx.send(e.kind).is_ok()
        })
        .unwrap();
        tx.send(EngineEvent::ChartsChanged).unwrap();
        let k = out_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(k, EngineEventKind::ChartsChanged);
    }

    fn var_of(var_deg: f64, zone: MagZone) -> Variation {
        Variation {
            var_deg,
            annual_change_deg: 0.0,
            zone,
            uncertainty_deg: f64::INFINITY,
            manual: false,
            expired: false,
            date_suspect: false,
            model_name: "WMM-2025".into(),
        }
    }

    fn follow(btw_deg: f64, var: Option<Variation>) -> FollowStatus {
        FollowStatus {
            next_index: 1,
            next_name: "B".into(),
            dtw_nm: 3.0,
            btw_deg,
            xte_nm: 0.0,
            eta: None,
            finished: false,
            var,
        }
    }

    #[test]
    fn follow_dto_has_magnetic_btw() {
        let d = FollowStatusDto::from(follow(358.0, Some(var_of(5.0, MagZone::Normal))));
        assert_eq!(d.btw_mag_deg, Some(353.0));
        assert_eq!(d.var.unwrap().var_deg, 5.0);
        let d = FollowStatusDto::from(follow(358.0, Some(var_of(5.0, MagZone::Blackout))));
        assert_eq!(d.btw_mag_deg, None);
        // The value still goes through, with its zone and a non-finite error.
        let v = d.var.unwrap();
        assert_eq!(v.zone, MagZoneDto::Blackout);
        assert!(v.uncertainty_deg.is_infinite());
        assert_eq!(FollowStatusDto::from(follow(10.0, None)).btw_mag_deg, None);
    }

    #[test]
    fn fix_event_has_magnetic_cog() {
        let fix = PositionFix {
            pos: LatLon {
                lat: 50.0,
                lon: 0.0,
            },
            sog_kn: Some(5.0),
            cog_deg: Some(358.0),
            accuracy_m: None,
            time: DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
            source: FixSource::Device,
        };
        let shown = dhruva_engine::motion::Motion {
            sog_kn: Some(5.0),
            cog_deg: Some(358.0),
            last_cog_deg: Some(358.0),
        };
        let d = EngineEventDto::from(EngineEvent::Fix {
            fix: fix.clone(),
            var: Some(var_of(5.0, MagZone::Normal)),
            shown,
        });
        assert_eq!(d.cog_mag_deg, Some(353.0));
        assert!(d.var.is_some());
        let d = EngineEventDto::from(EngineEvent::Fix {
            fix: fix.clone(),
            var: Some(var_of(5.0, MagZone::Blackout)),
            shown: Default::default(),
        });
        assert_eq!(d.cog_mag_deg, None);
        let d = EngineEventDto::from(EngineEvent::Fix {
            fix,
            var: None,
            shown: Default::default(),
        });
        assert_eq!(d.cog_mag_deg, None);
        assert!(d.var.is_none());
    }

    #[test]
    fn fix_event_dto_has_shown_motion_and_magnetic_from_it() {
        // Raw course 80, shown (smoothed) course 100, variation 10 E: the
        // magnetic course comes from the shown one (100 - 10 = 90), not the
        // raw one (which would give 70).
        let fix = PositionFix {
            pos: LatLon {
                lat: 50.0,
                lon: 0.0,
            },
            sog_kn: Some(5.0),
            cog_deg: Some(80.0),
            accuracy_m: None,
            time: DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
            source: FixSource::Device,
        };
        let shown = dhruva_engine::motion::Motion {
            sog_kn: Some(4.5),
            cog_deg: Some(100.0),
            last_cog_deg: Some(100.0),
        };
        let d = EngineEventDto::from(EngineEvent::Fix {
            fix,
            var: Some(var_of(10.0, MagZone::Normal)),
            shown,
        });
        assert_eq!(d.cog_mag_deg, Some(90.0));
        let m = d.shown.unwrap();
        assert_eq!(m.sog_kn, Some(4.5));
        assert_eq!(m.cog_deg, Some(100.0));
        assert_eq!(m.last_cog_deg, Some(100.0));
        assert!(d.gps_request.is_none());
    }

    #[test]
    fn gps_request_event_dto() {
        let d = EngineEventDto::from(EngineEvent::GpsRequest(dhruva_engine::GpsRequest {
            interval_ms: 5000,
            recording: true,
            following: false,
        }));
        assert_eq!(d.kind, EngineEventKind::GpsRequest);
        let r = d.gps_request.unwrap();
        assert_eq!(r.interval_ms, 5000);
        assert!(r.recording);
        assert!(!r.following);
        assert!(d.fix.is_none() && d.shown.is_none());
    }

    fn t(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + secs, 0).unwrap()
    }

    fn pt(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }

    fn mark(number: u32) -> MobMark {
        MobMark {
            id: Uuid::new_v4(),
            number,
            origin: dhruva_engine::MarkOrigin::Pressed,
            pressed_at: t(0),
            pos: Some(pt(50.0, -1.0)),
            fix_time: Some(t(0)),
            fix_age_s: Some(1.0),
            accuracy_m: Some(4.0),
            filled_at: Some(t(0)),
            source: Some(FixSource::Device),
            last_known: None,
            history: vec![],
        }
    }

    fn active(marks: Vec<MobMark>, causes: Vec<CauseState>) -> MobState {
        MobState::Active(MobActive {
            marks,
            target: None,
            guidance: None,
            causes,
            sounding: true,
            elapsed_s: 7,
            tick_seq: 0,
            save_error: None,
            restored: false,
            simulator_note: false,
            suspended_route: None,
        })
    }

    fn dto_of(s: MobState) -> MobStateDto {
        MobStateDto::from(s)
    }

    #[test]
    fn inactive_mob_is_an_empty_dto() {
        let d = dto_of(MobState::Inactive);
        assert!(!d.active);
        assert!(d.marks.is_empty() && d.causes.is_empty());
        assert!(!d.sounding && !d.restored && !d.simulator_note);
        assert_eq!(d.elapsed_s, 0);
        assert!(d.target_id.is_none() && d.guidance.is_none());
        assert!(d.save_error.is_none() && d.suspended_route.is_none());
    }

    #[test]
    fn pending_mark_has_no_position_but_a_last_known() {
        let mut m = mark(1);
        m.pos = None;
        m.fix_time = None;
        m.filled_at = None;
        m.source = None;
        m.accuracy_m = None;
        m.last_known = Some(dhruva_engine::mob::LastKnown {
            pos: pt(49.5, -2.0),
            received_at: t(-185),
        });
        let d = dto_of(active(vec![m], vec![]));
        assert!(d.active);
        let m = &d.marks[0];
        assert_eq!(m.pos, None);
        assert_eq!(
            m.last_known,
            Some(LatLonDto {
                lat: 49.5,
                lon: -2.0
            })
        );
        assert_eq!(m.last_known_age_s, Some(185));
        assert_eq!(m.filled_late_s, None);
        assert!(!m.simulated);
        assert_eq!(m.number, 1);
        assert_eq!(m.pressed_at_ms, t(0).timestamp_millis());
        assert!(Uuid::parse_str(&m.id).is_ok());
    }

    #[test]
    fn placed_mark_says_so_and_has_no_filled_late() {
        let mut m = mark(1);
        m.origin = dhruva_engine::MarkOrigin::Placed;
        m.filled_at = Some(t(120));
        let d = dto_of(active(vec![m], vec![]));
        assert!(d.marks[0].placed_by_hand);
        assert_eq!(d.marks[0].filled_late_s, None);
        let d = dto_of(active(vec![mark(1)], vec![]));
        assert!(!d.marks[0].placed_by_hand);
    }

    #[test]
    fn moved_mark_reports_moved_and_no_late_fill() {
        let mut m = mark(1);
        m.filled_at = Some(t(120));
        m.history = vec![pt(50.0, -1.5)];
        let d = dto_of(active(vec![m], vec![]));
        assert!(d.marks[0].moved_by_hand);
        assert!(!d.marks[0].placed_by_hand);
        assert_eq!(d.marks[0].filled_late_s, None);
        let d = dto_of(active(vec![mark(1)], vec![]));
        assert!(!d.marks[0].moved_by_hand);
    }

    #[test]
    fn mark_filled_late_reports_the_delay() {
        let mut m = mark(2);
        m.filled_at = Some(t(120));
        m.source = Some(FixSource::Simulator);
        let d = dto_of(active(vec![m], vec![]));
        assert_eq!(d.marks[0].filled_late_s, Some(120));
        assert!(d.marks[0].simulated);
        assert_eq!(d.marks[0].accuracy_m, Some(4.0));
        // Filled at the press: no delay is shown.
        let d = dto_of(active(vec![mark(1)], vec![]));
        assert_eq!(d.marks[0].filled_late_s, None);
        assert!(!d.marks[0].simulated);
    }

    #[test]
    fn causes_keep_their_order_and_details() {
        let causes = vec![
            CauseState {
                cause: MobCause::Press,
                acknowledged: true,
            },
            CauseState {
                cause: MobCause::GpsLost { since: t(30) },
                acknowledged: false,
            },
            CauseState {
                cause: MobCause::PoorAccuracy { accuracy_m: 62.0 },
                acknowledged: false,
            },
            CauseState {
                cause: MobCause::StateLost,
                acknowledged: false,
            },
        ];
        let d = dto_of(active(vec![mark(1)], causes));
        let kinds: Vec<_> = d.causes.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [
                MobCauseKind::Press,
                MobCauseKind::GpsLost,
                MobCauseKind::PoorAccuracy,
                MobCauseKind::StateLost
            ]
        );
        assert!(d.causes[0].acknowledged && !d.causes[1].acknowledged);
        assert_eq!(d.causes[0].since_ms, None);
        assert_eq!(d.causes[1].since_ms, Some(t(30).timestamp_millis()));
        assert_eq!(d.causes[2].accuracy_m, Some(62.0));
        assert_eq!(d.causes[1].accuracy_m, None);
        assert!(d.sounding);
        assert_eq!(d.elapsed_s, 7);
    }

    #[test]
    fn mob_unknown_poor_accuracy_is_none() {
        for a in [f64::MAX, f64::INFINITY, f64::NAN] {
            let d = MobCauseDto::from(MobCause::PoorAccuracy { accuracy_m: a });
            assert_eq!(d.kind, MobCauseKind::PoorAccuracy);
            assert_eq!(d.accuracy_m, None, "{a}");
        }
        let d = MobCauseDto::from(MobCause::PoorAccuracy { accuracy_m: 150.0 });
        assert_eq!(d.accuracy_m, Some(150.0));
    }

    #[test]
    fn engine_fields_and_guidance_pass_through() {
        let m = mark(1);
        let id = m.id;
        let MobState::Active(mut a) = active(vec![m], vec![]) else {
            unreachable!()
        };
        a.target = Some(id);
        a.save_error = Some("disk".into());
        a.restored = true;
        a.simulator_note = true;
        a.suspended_route = Some("Home".into());
        a.guidance = Some(dhruva_engine::Guidance {
            distance_nm: 0.25,
            bearing_deg: 358.0,
            var: Some(var_of(5.0, MagZone::Normal)),
            bearing_mag_deg: Some(353.0),
            boat: pt(50.1, -1.1),
            cog_deg: Some(90.0),
            sog_kn: None,
            fix_received_at: t(0),
            source: FixSource::Device,
        });
        let d = dto_of(MobState::Active(a));
        assert_eq!(d.target_id, Some(id.to_string()));
        assert_eq!(d.save_error.as_deref(), Some("disk"));
        assert!(d.restored && d.simulator_note);
        assert_eq!(d.suspended_route.as_deref(), Some("Home"));
        let g = d.guidance.unwrap();
        assert_eq!(g.bearing_mag_deg, Some(353.0));
        assert_eq!(g.var.unwrap().var_deg, 5.0);
        assert_eq!(g.cog_deg, Some(90.0));
        assert_eq!(g.sog_kn, None);
        assert_eq!(
            g.boat,
            LatLonDto {
                lat: 50.1,
                lon: -1.1
            }
        );
    }

    #[test]
    fn clear_report_maps_counts_and_route_name() {
        let r = MobClearReportDto::from(MobClearReport {
            saved: vec![Uuid::new_v4(), Uuid::new_v4()],
            skipped: vec![3],
            resume_route: Some((Uuid::new_v4(), "Home".into())),
            track: MobClearTrack::Saved,
        });
        assert_eq!(r.track, MobClearTrackDto::Saved);
        for (from, to) in [
            (MobClearTrack::None, MobClearTrackDto::None),
            (MobClearTrack::NotYet, MobClearTrackDto::NotYet),
        ] {
            assert_eq!(MobClearTrackDto::from(from), to);
        }
        assert_eq!(r.saved, 2);
        assert_eq!(r.skipped, vec![3]);
        assert_eq!(r.resume_route_name.as_deref(), Some("Home"));
    }

    #[test]
    fn mob_event_becomes_a_mob_dto() {
        let d = EngineEventDto::from(EngineEvent::Mob(active(vec![mark(1)], vec![])));
        assert_eq!(d.kind, EngineEventKind::Mob);
        assert!(d.mob.unwrap().active);
        let d = EngineEventDto::from(EngineEvent::Mob(MobState::Inactive));
        assert_eq!(d.kind, EngineEventKind::Mob);
        assert!(!d.mob.unwrap().active);
    }

    #[test]
    fn mob_events_reach_the_sink() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        forward_events(std::thread::Builder::new(), rx, move |e| {
            out_tx.send(e).is_ok()
        })
        .unwrap();
        tx.send(EngineEvent::Mob(active(vec![mark(1)], vec![])))
            .unwrap();
        let e = out_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert_eq!(e.kind, EngineEventKind::Mob);
        assert!(e.mob.unwrap().active);
    }

    #[test]
    fn mob_calls_with_a_bad_id_are_invalid_input() {
        let (e, dir) = open_test_engine();
        let kind = |r: Result<(), BridgeError>| r.unwrap_err().kind;
        assert_eq!(
            kind(e.set_mob_target("nope".into())),
            BridgeErrorKind::InvalidInput
        );
        assert_eq!(
            kind(e.move_mob_mark("nope".into(), LatLonDto { lat: 1.0, lon: 1.0 })),
            BridgeErrorKind::InvalidInput
        );
        assert_eq!(
            kind(e.undo_mob_move("nope".into())),
            BridgeErrorKind::InvalidInput
        );
        assert_eq!(
            kind(e.undo_mob_move(Uuid::new_v4().to_string())),
            BridgeErrorKind::NotFound
        );
        // A well-formed id of no mark is not found.
        assert_eq!(
            kind(e.set_mob_target(Uuid::new_v4().to_string())),
            BridgeErrorKind::NotFound
        );
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mark_mob_through_the_bridge_is_active_and_clears() {
        let (e, dir) = open_test_engine();
        assert!(!e.mob_state().active);
        let d = e.mark_mob();
        assert!(d.active);
        assert_eq!(d.marks.len(), 1);
        assert_eq!(d.marks[0].pos, None, "no fix yet: the mark is pending");
        assert!(e.mob_state().active);
        e.silence_mob();
        let r = e.clear_mob(0).unwrap();
        assert_eq!(r.skipped, vec![1]);
        assert!(!e.mob_state().active);
        assert_eq!(e.mob_restore_error(), None);
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn set_chart_folder_order_round_trips() {
        let (e, dir) = open_test_engine();
        let mut folders = vec![];
        for n in ["a", "b"] {
            let f = dir.join("charts").join(n);
            std::fs::create_dir_all(&f).unwrap();
            let db = rusqlite::Connection::open(f.join("p.mbtiles")).unwrap();
            db.execute_batch(
                "CREATE TABLE metadata (name TEXT, value TEXT);
                 CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
            )
            .unwrap();
            folders.push(f.to_string_lossy().into_owned());
        }
        e.set_chart_dirs(folders.clone());
        let before = e.chart_folder_order();
        assert_eq!(before.len(), 2, "{before:?}");
        let flipped: Vec<String> = before.iter().rev().cloned().collect();
        e.set_chart_folder_order(flipped.clone()).unwrap();
        assert_eq!(e.chart_folder_order(), flipped);
        assert!(!e.chart_bands().is_empty());
        // A folder with no chart is refused and nothing changes.
        let bad = e.set_chart_folder_order(vec![
            flipped[0].clone(),
            dir.join("charts/nope").to_string_lossy().into_owned(),
        ]);
        assert_eq!(bad.unwrap_err().kind, BridgeErrorKind::InvalidInput);
        assert_eq!(e.chart_folder_order(), flipped);
        // A band out of range is refused by both tile calls.
        let n = e.chart_bands().len() as u32;
        let r = e.render_band_tile(n, 0, 0, 0, ColourModeDto::Day);
        assert_eq!(r.unwrap_err().kind, BridgeErrorKind::InvalidInput);
        let r = e.vector_band_tile(n, 0, 0, 0, 3.0);
        assert_eq!(r.unwrap_err().kind, BridgeErrorKind::InvalidInput);
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn open_test_engine() -> (DhruvaEngine, std::path::PathBuf) {
        // Under TMPDIR; callers remove the folder.
        let dir = tempfile::TempDir::new().unwrap().keep();
        let e = DhruvaEngine::open(
            dir.to_string_lossy().into_owned(),
            vec![],
            false,
            vec![],
            None,
        )
        .unwrap();
        (e, dir)
    }

    /// Every call still marked `#[frb(sync)]` runs on the UI isolate, so it
    /// must never wait on the main data file (issue #50).
    fn run_sync_calls(e: &DhruvaEngine, mut check: impl FnMut(&str, &mut dyn FnMut())) {
        let a = || LatLonDto {
            lat: 10.0,
            lon: 20.0,
        };
        macro_rules! call {
            ($name:expr, $e:expr) => {
                check($name, &mut || {
                    let _ = $e;
                })
            };
        }
        call!("overlay_packs_on", e.overlay_packs_on());
        call!("s52_colours", e.s52_colours(ColourModeDto::Day));
        call!("s52_shallow_colours", e.s52_shallow_colours());
        call!("s52_atlas", e.s52_atlas(ColourModeDto::Day));
        call!("s52_symbols", e.s52_symbols());
        call!("s52_settings", e.s52_settings());
        call!("s52_restore_error", e.s52_restore_error());
        call!("chart_dirs", e.chart_dirs());
        call!("chart_folder_order", e.chart_folder_order());
        call!("chart_bands", e.chart_bands());
        call!("charts", e.charts());
        call!("chart_errors", e.chart_errors());
        call!("active_chart_group", e.active_chart_group());
        call!("list_auto_chart_groups", e.list_auto_chart_groups());
        call!("auto_chart_groups_on", e.auto_chart_groups_on());
        call!("take_group_notice", e.take_group_notice());
        call!("any_chart_switched", e.any_chart_switched());
        call!(
            "charts_here",
            e.charts_here(10.0, 20.0, 9.0, 19.0, 11.0, 21.0, 8)
        );
        call!("chart_detail", e.chart_detail());
        call!("hidden_charts", e.hidden_charts());
        call!("switched_off_charts", e.switched_off_charts());
        call!(
            "push_fix",
            e.push_fix(PositionFixDto {
                pos: a(),
                sog_kn: Some(1.0),
                cog_deg: Some(90.0),
                accuracy_m: Some(5.0),
                time_ms: 1_700_000_000_000,
                source: FixSourceDto::Device,
            })
        );
        call!("set_simulator", e.set_simulator(None));
        call!("last_fix", e.last_fix());
        call!("position_is_old", e.position_is_old());
        call!("position_missing", e.position_missing());
        call!("boat_gps", e.boat_gps());
        call!("set_boat_gps", e.set_boat_gps(true));
        call!("variation_at", e.variation_at(10.0, 20.0));
        call!(
            "range_bearing",
            e.range_bearing(
                a(),
                LatLonDto {
                    lat: 11.0,
                    lon: 21.0
                }
            )
        );
        call!("magnetic_bearing", e.magnetic_bearing(10.0, 20.0, 90.0));
        call!("magnetic_model", e.magnetic_model());
        call!("manual_variation", e.manual_variation());
        call!("arm_anchor", e.arm_anchor(Some(a()), 30.0));
        call!("anchor_state", e.anchor_state());
        call!("anchor_restore_error", e.anchor_restore_error());
        call!("anchor_config", e.anchor_config());
        call!("disarm_anchor", e.disarm_anchor());
        call!("mark_mob", e.mark_mob());
        call!("silence_mob", e.silence_mob());
        call!("set_mob_target", e.set_mob_target("none".into()));
        call!("move_mob_mark", e.move_mob_mark("none".into(), a()));
        call!("undo_mob_move", e.undo_mob_move("none".into()));
        call!("data_store_error", e.data_store_error());
        call!("plugin_panel", e.plugin_panel("a.b".into(), "main".into()));
        call!("plugin_panels", e.plugin_panels());
        call!(
            "plugin_settings_schema",
            e.plugin_settings_schema("a.b".into())
        );
        call!("plugin_palette", e.plugin_palette(ColourModeDto::Night));
        call!("field_palette", e.field_palette(ColourModeDto::Night));
        call!("plugin_cancel_job", e.plugin_cancel_job("a.b".into(), 1));
        call!(
            "plugin_set_colour_mode",
            e.plugin_set_colour_mode(ColourModeDto::Dusk)
        );
        // The sync field calls.
        call!("set_chart_time", e.set_chart_time(Some(1_000)));
        call!("chart_time", e.chart_time());
        call!("set_foreground", e.set_foreground(true));
        call!("drafts", e.drafts());
        call!("dismiss_draft", e.dismiss_draft(Uuid::new_v4().to_string()));
        call!("take_data_notice", e.take_data_notice());
        call!("follow_note", e.follow_note());
        call!("mob_state", e.mob_state());
        call!("mob_restore_error", e.mob_restore_error());
        call!("resume_suspended_route", e.resume_suspended_route());
        call!("discard_suspended_route", e.discard_suspended_route());
        call!("deactivate_route", e.deactivate_route());
        call!("active_route_id", e.active_route_id());
        call!("active_route_next", e.active_route_next());
        call!("follow_status", e.follow_status());
        call!("stop_track", e.stop_track());
        call!("recording_track", e.recording_track());
        call!("tide_sources", e.tide_sources());
        call!("remove_tide_source", e.remove_tide_source("none".into()));
        call!("move_tide_source", e.move_tide_source("none".into(), true));
        call!(
            "set_builtin_tides_enabled",
            e.set_builtin_tides_enabled("none".into(), true)
        );
    }

    #[test]
    fn sync_calls_never_touch_the_main_file_on_the_calling_thread() {
        let dir = tempfile::TempDir::new().unwrap();
        let e = DhruvaEngine::open(
            dir.path().display().to_string(),
            vec![],
            false,
            vec![],
            None,
        )
        .unwrap();
        run_sync_calls(&e, |name, f| {
            let before = dhruva_engine::Engine::main_ways_on_this_thread();
            f();
            let after = dhruva_engine::Engine::main_ways_on_this_thread();
            assert_eq!(before, after, "sync call `{name}` took the main file");
        });
    }

    /// Same check with the main file held by another connection: a call
    /// that reached it would wait. Counted, not timed.
    #[test]
    fn sync_calls_skip_the_main_file_while_another_connection_holds_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let e = DhruvaEngine::open(
            dir.path().display().to_string(),
            vec![],
            false,
            vec![],
            None,
        )
        .unwrap();
        let other = rusqlite::Connection::open(dir.path().join("dhruva.sqlite")).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        run_sync_calls(&e, |name, f| {
            let before = dhruva_engine::Engine::main_ways_on_this_thread();
            f();
            let after = dhruva_engine::Engine::main_ways_on_this_thread();
            assert_eq!(before, after, "sync call `{name}` took the main file");
        });
        other.execute_batch("ROLLBACK").unwrap();
    }

    #[test]
    fn range_bearing_uses_the_project_earth() {
        let (e, dir) = open_test_engine();
        let a = LatLonDto { lat: 0.0, lon: 0.0 };
        let b = LatLonDto { lat: 1.0, lon: 0.0 };
        let r = e.range_bearing(a, b);
        // One degree of latitude on a 3440.065 nm earth.
        assert!((r.distance_nm - 3440.065 * 1f64.to_radians()).abs() < 1e-6);
        assert!(r.bearing_deg.abs() < 1e-9 || (r.bearing_deg - 360.0).abs() < 1e-9);
        let r = e.range_bearing(
            a,
            LatLonDto {
                lat: 0.0,
                lon: -1.0,
            },
        );
        assert!((r.bearing_deg - 270.0).abs() < 1e-9);
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn magnetic_bearing_follows_the_variation_and_blackout() {
        let (e, dir) = open_test_engine();
        let v = e.variation_at(50.0, 0.0).var_deg;
        let m = e.magnetic_bearing(50.0, 0.0, 10.0).unwrap();
        assert!((m - (10.0 - v).rem_euclid(360.0)).abs() < 1e-9);
        // Near the north magnetic pole there is no magnetic bearing.
        assert_eq!(e.variation_at(85.8, 139.0).zone, MagZoneDto::Blackout);
        assert_eq!(e.magnetic_bearing(85.8, 139.0, 10.0), None);
        // A manual value is shown even there.
        e.set_manual_variation(Some(3.0)).unwrap();
        assert_eq!(e.magnetic_bearing(85.8, 139.0, 10.0), Some(7.0));
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn bad_file_has_its_own_kind() {
        let e = BridgeError::from(EngineError::BadFile("x.COF: bad".into()));
        assert_eq!(e.kind, BridgeErrorKind::BadFile);
        assert!(e.message.contains("x.COF"));
    }

    fn sim(lat: f64, lon: f64, sog_kn: f64, cog_deg: f64) -> SimConfigDto {
        SimConfigDto {
            start: LatLonDto { lat, lon },
            sog_kn,
            cog_deg,
        }
    }

    #[test]
    fn simulator_config_is_checked() {
        for ok in [
            sim(15.0, 73.8, 0.0, 0.0),
            sim(-90.0, -180.0, 30.0, 360.0),
            sim(90.0, 180.0, 6.0, 359.9),
        ] {
            assert!(SimConfig::try_from(ok).is_ok(), "{ok:?}");
        }
        for bad in [
            sim(15.0, 73.8, f64::NAN, 0.0),
            sim(15.0, 73.8, f64::INFINITY, 0.0),
            sim(15.0, 73.8, -1.0, 0.0),
            sim(15.0, 73.8, 5.0, -0.1),
            sim(15.0, 73.8, 5.0, 360.1),
            sim(15.0, 73.8, 5.0, f64::NAN),
            sim(90.1, 73.8, 5.0, 0.0),
            sim(15.0, -180.1, 5.0, 0.0),
            sim(f64::NAN, 73.8, 5.0, 0.0),
            sim(15.0, f64::INFINITY, 5.0, 0.0),
        ] {
            match SimConfig::try_from(bad) {
                Err(e) => assert_eq!(e.kind, BridgeErrorKind::InvalidInput, "{bad:?}"),
                Ok(_) => panic!("accepted {bad:?}"),
            }
        }
    }

    #[test]
    fn dto_round_trip_group() {
        let dto = ChartGroupDto {
            id: "g1".into(),
            name: "Coast".into(),
            elements: vec![GroupElementDto {
                path: "/charts/in".into(),
                excluded: vec!["/charts/in/skip".into(), "/charts/in/b.kap".into()],
            }],
        };
        let g = ChartGroup::from(dto.clone());
        assert_eq!(g.id, "g1");
        assert_eq!(g.elements[0].path, PathBuf::from("/charts/in"));
        assert_eq!(g.elements[0].excluded.len(), 2);
        let back = ChartGroupDto::from(g);
        assert_eq!(back, dto);
    }

    #[test]
    fn s52_dtos_round_trip() {
        for category in [
            DisplayCategory::Base,
            DisplayCategory::Standard,
            DisplayCategory::Other,
        ] {
            let s = S52Settings {
                shallow_m: 1.5,
                safety_m: 4.0,
                deep_m: 12.0,
                category,
                text: false,
                show_names: true,
                show_light_descriptions: false,
                show_soundings: true,
            };
            assert_eq!(S52Settings::from(S52SettingsDto::from(s.clone())), s);
            let s = S52Settings {
                show_names: false,
                show_light_descriptions: true,
                ..s
            };
            assert_eq!(S52Settings::from(S52SettingsDto::from(s.clone())), s);
        }
        let d = S52SymbolDto::from((7, [1, 2, 3, 4], [-5, 6], [0.96, 1.28]));
        assert_eq!(
            d,
            S52SymbolDto {
                id: 7,
                x: 1,
                y: 2,
                w: 3,
                h: 4,
                pivot_x: -5,
                pivot_y: 6,
                width_mm: 0.96,
                height_mm: 1.28,
            }
        );
    }

    #[test]
    fn enc_has_its_own_kind() {
        let info = ChartInfo {
            path: PathBuf::from("/c/US5NY1DE.000"),
            name: "US5NY1DE".into(),
            kind: ChartKind::Enc,
            bounds: dhruva_core::Bounds {
                south: 40.0,
                west: -74.0,
                north: 40.1,
                east: -73.9,
            },
            scale: 22_000,
        };
        assert_eq!(ChartInfoDto::from(info).kind, ChartKindDto::Enc);
    }

    #[test]
    fn new_chart_group_ids_are_distinct_uuids() {
        let (a, b) = (new_chart_group_id(), new_chart_group_id());
        assert_ne!(a, b);
        assert!(Uuid::parse_str(&a).is_ok());
    }

    // Tides.

    fn tide_info(flood: Option<f64>) -> dhruva_tides::StationInfo {
        dhruva_tides::StationInfo {
            id: dhruva_tides::StationId("builtin:xtide#1".into()),
            name: "Test".into(),
            kind: dhruva_tides::StationKind::Current,
            is_reference: false,
            pos: LatLon { lat: 1.0, lon: 2.0 },
            zone: "UTC".into(),
            zone_known: true,
            source_name: "src".into(),
            data_source: "data".into(),
            reference_name: Some("Ref".into()),
            flood_dir_deg: flood,
            ebb_dir_deg: None,
        }
    }

    #[test]
    fn tides_changed_has_its_own_event_kind() {
        let d = EngineEventDto::from(EngineEvent::PositionOld);
        assert_eq!(d.kind, EngineEventKind::PositionOld);
        let d = EngineEventDto::from(EngineEvent::TidesChanged);
        assert_eq!(d.kind, EngineEventKind::TidesChanged);
        assert!(d.fix.is_none() && d.anchor.is_none() && d.follow.is_none());
        // And a charts event is still a charts event.
        let d = EngineEventDto::from(EngineEvent::ChartsChanged);
        assert_eq!(d.kind, EngineEventKind::ChartsChanged);
    }

    #[test]
    fn data_changed_has_its_own_event_kind() {
        let d = EngineEventDto::from(EngineEvent::DataChanged);
        assert_eq!(d.kind, EngineEventKind::DataChanged);
        assert!(d.fix.is_none() && d.anchor.is_none() && d.follow.is_none());
    }

    #[test]
    fn data_store_event_carries_the_error_or_none() {
        let d = EngineEventDto::from(EngineEvent::DataStore(Some(
            dhruva_engine::DataStoreError {
                message: "broken".into(),
                can_start_new: true,
                cause: DataStoreCause::Damaged,
            },
        )));
        assert_eq!(d.kind, EngineEventKind::DataStore);
        let e = d.data_store.unwrap();
        assert_eq!(e.message, "broken");
        assert!(e.can_start_new);
        let d = EngineEventDto::from(EngineEvent::DataStore(None));
        assert_eq!(d.kind, EngineEventKind::DataStore);
        assert!(d.data_store.is_none());
    }

    #[test]
    fn data_store_error_none_on_fresh_open() {
        let dir = tempfile::TempDir::new().unwrap();
        let eng = DhruvaEngine::open(
            dir.path().join("data").display().to_string(),
            vec![],
            false,
            vec![],
            None,
        )
        .unwrap();
        assert!(eng.data_store_error().is_none());
        assert!(eng.take_data_notice().is_none());
        assert!(eng.follow_note().is_none());
        // Nothing is damaged, so a new file is refused.
        assert!(eng.start_new_data_file().is_err());
    }

    #[test]
    fn gpx_preview_item_keeps_its_skip_reason() {
        let item = dhruva_engine::PreviewItem {
            index: 3,
            name: "Dock".into(),
            points: 1,
            skip_reason: Some("already in Dhruva".into()),
        };
        let d = PreviewItemDto::from(item);
        assert_eq!(d.index, 3);
        assert_eq!(d.skip_reason.as_deref(), Some("already in Dhruva"));
    }

    #[test]
    fn export_check_uses_the_engines_limit() {
        let limit = dhruva_engine::gpx::TRACK_POINT_LIMIT;
        let ok = export_check(limit);
        assert!(!ok.too_many);
        assert_eq!(ok.limit as usize, limit);
        assert_eq!(ok.points as usize, limit);
        let over = export_check(limit + 1);
        assert!(over.too_many);
        assert_eq!(over.points as usize, limit + 1);
        // A count that does not fit u32 stays "too many".
        assert!(export_check(usize::MAX).too_many);
    }

    #[test]
    fn gpx_selection_converts_indexes() {
        let sel = dhruva_engine::GpxSelection::from(GpxSelectionDto {
            waypoints: vec![0, 2],
            routes: vec![],
            tracks: vec![1],
        });
        assert_eq!(sel.waypoints, vec![0, 2]);
        assert_eq!(sel.tracks, vec![1]);
    }

    #[test]
    fn tide_event_kinds_convert() {
        use dhruva_tides::EventKind as K;
        let pairs = [
            (K::High, TideEventKindDto::High),
            (K::Low, TideEventKindDto::Low),
            (K::Slack, TideEventKindDto::Slack),
            (K::MaxFlood, TideEventKindDto::MaxFlood),
            (K::MaxEbb, TideEventKindDto::MaxEbb),
        ];
        for (k, want) in pairs {
            assert_eq!(TideEventKindDto::from(k), want);
        }
    }

    #[test]
    fn tide_station_optional_directions() {
        let d = TideStationInfoDto::from(tide_info(Some(45.0)));
        assert_eq!(d.kind, TideStationKindDto::Current);
        assert_eq!(d.flood_dir_deg, Some(45.0));
        assert_eq!(d.ebb_dir_deg, None);
        assert_eq!(d.reference_name.as_deref(), Some("Ref"));
        assert_eq!((d.lat, d.lon), (1.0, 2.0));
        assert_eq!(d.id, "builtin:xtide#1");
        let d = TideStationInfoDto::from(tide_info(None));
        assert_eq!(d.flood_dir_deg, None);
    }

    #[test]
    fn tide_prediction_converts_times_to_ms() {
        let p = dhruva_tides::Prediction {
            info: tide_info(None),
            points: vec![(100, 1.5), (700, 2.5)],
            events: vec![dhruva_tides::Event {
                t_s: 400,
                kind: dhruva_tides::EventKind::High,
                value: 3.0,
            }],
            utc_offset_s: -3600,
            event_offsets_s: vec![-7200],
        };
        let d = TidePredictionDto::from_engine(p, Some((2.5, 90.0)));
        assert_eq!(d.points_ms, vec![100_000, 700_000]);
        assert_eq!(d.values, vec![1.5, 2.5]);
        assert_eq!(d.events.len(), 1);
        assert_eq!(d.events[0].t_ms, 400_000);
        assert_eq!(d.events[0].station_offset_s, -7200);
        assert_eq!(d.events[0].kind, TideEventKindDto::High);
        assert_eq!(d.station_offset_s, -3600);
        assert_eq!((d.distance_nm, d.bearing_deg), (Some(2.5), Some(90.0)));
        let p = dhruva_tides::Prediction {
            info: tide_info(None),
            points: vec![],
            events: vec![],
            utc_offset_s: 0,
            event_offsets_s: vec![],
        };
        let d = TidePredictionDto::from_engine(p, None);
        assert_eq!((d.distance_nm, d.bearing_deg), (None, None));
    }

    #[test]
    fn tide_error_text_is_the_engine_text() {
        let e = BridgeError::from(EngineError::Tide(
            "No prediction for 2200 in this data".into(),
        ));
        assert_eq!(e.message, "No prediction for 2200 in this data");
    }

    #[test]
    fn prediction_error_for_a_year_outside_the_data_is_exact() {
        let dir = tempfile::TempDir::new().unwrap();
        let eng = DhruvaEngine::open(
            dir.path().join("data").display().to_string(),
            vec![],
            false,
            vec![],
            None,
        )
        .unwrap();
        assert!(
            eng.engine
                .wait_for_tides(std::time::Duration::from_secs(120))
        );
        let sources = eng.tide_sources();
        assert!(
            sources
                .iter()
                .any(|s| s.key == "builtin:xtide" && !s.loading)
        );
        let id = eng
            .tide_stations_in(37.4, -122.7, 38.0, -122.2, 1_766_232_000_000, 300)
            .unwrap()
            .into_iter()
            .find(|s| s.info.name.starts_with("San Francisco,"))
            .expect("San Francisco")
            .info
            .id;
        let far = 7_258_118_400_000; // 2200-01-01
        let err = eng
            .tide_prediction(id.clone(), far, far + 86_400_000)
            .unwrap_err();
        assert_eq!(err.message, "No prediction for 2200 in this data");
        // A good year works and has events.
        let ok = eng
            .tide_prediction(
                id.clone(),
                1_766_232_000_000,
                1_766_232_000_000 + 86_400_000,
            )
            .unwrap();
        assert!(!ok.points_ms.is_empty() && !ok.events.is_empty());
        let day = eng.tide_station_day(id.clone(), 2026, 12, 20).unwrap();
        assert_eq!(day.end_ms - day.start_ms, 86_400_000);
        assert!(eng.tide_station_day(id, 2026, 13, 1).is_err());
        assert!(eng.tide_stations_in(0.0, 0.0, 1.0, 1.0, 0, -1).is_err());
    }

    // Plugins (plan Task 15).

    fn node(id: &str, kind: proto::UiKind, children: Vec<proto::UiNode>) -> proto::UiNode {
        proto::UiNode::new(id, kind, children)
    }

    #[test]
    fn plugin_dtos_round_trip() {
        use dhruva_engine::plugins::package::{HostRule, Signature, Trust};
        use dhruva_engine::plugins::{NoticeView, PluginEvent, PluginState};

        // A panel tree keeps its shape and its values.
        let tree = node(
            "root",
            proto::UiKind::Column,
            vec![
                node(
                    "t",
                    proto::UiKind::Toggle {
                        label: "Rings".into(),
                        on: true,
                    },
                    vec![],
                ),
                node(
                    "tab",
                    proto::UiKind::Table {
                        columns: vec!["a".into(), "b".into()],
                        rows: vec![vec!["1".into(), "2".into()]],
                    },
                    vec![],
                ),
                node(
                    "n",
                    proto::UiKind::Number {
                        label: "Step".into(),
                        value: 2.0,
                        min: 0.5,
                        max: 10.0,
                        step: 0.5,
                        quantity: proto::Quantity::DistanceNm,
                        slider: true,
                    },
                    vec![],
                ),
                node(
                    "c",
                    proto::UiKind::Chart {
                        kind: proto::ChartKind::Line,
                        x: proto::Axis::Time,
                        series: vec![proto::Series {
                            name: "s".into(),
                            points: vec![(1.0, 2.0), (3.0, 4.0)],
                        }],
                    },
                    vec![],
                ),
            ],
        );
        let d = ui_node_dto(&tree);
        assert_eq!(d.kind, UiKindDto::Column);
        assert_eq!(d.children.len(), 4);
        assert_eq!(d.children[0].kind, UiKindDto::Toggle);
        assert_eq!(d.children[0].label.as_deref(), Some("Rings"));
        assert_eq!(d.children[0].on, Some(true));
        assert_eq!(d.children[1].columns, ["a", "b"]);
        assert_eq!(d.children[1].rows, [["1", "2"]]);
        assert_eq!(d.children[2].number, Some(2.0));
        assert_eq!(d.children[2].quantity, Some(QuantityDto::DistanceNm));
        assert_eq!(d.children[2].slider, Some(true));
        let chart = d.children[3].chart.as_ref().unwrap();
        assert_eq!(chart.series[0].points.len(), 2);
        assert_eq!(chart.series[0].points[1].y, 4.0);

        // A very deep tree (the engine refuses one, but the bridge must not
        // trust that) is cut, never a stack overflow.
        let mut deep = node("leaf", proto::UiKind::Divider, vec![]);
        for i in 0..5000 {
            deep = node(&format!("n{i}"), proto::UiKind::Column, vec![deep]);
        }
        let mut depth = 0;
        let mut cur = &ui_node_dto(&deep);
        while let Some(c) = cur.children.first() {
            depth += 1;
            cur = c;
        }
        assert!(depth <= UI_DEPTH_MAX, "depth {depth}");
        drop(deep);

        // A panel action needs the field of its kind.
        let ok = |a: UiActionDto| proto::UiAction::try_from(a);
        let none = || UiActionDto {
            kind: UiActionKind::Press,
            on: None,
            index: None,
            number: None,
            text: None,
            utc_ms: None,
            at: None,
            area: None,
            name: None,
        };
        assert_eq!(ok(none()).unwrap(), proto::UiAction::Press);
        let a = UiActionDto {
            kind: UiActionKind::SetBool,
            on: Some(true),
            ..none()
        };
        assert_eq!(ok(a).unwrap(), proto::UiAction::SetBool(true));
        let a = UiActionDto {
            kind: UiActionKind::SetChoice,
            index: Some(2),
            ..none()
        };
        assert_eq!(ok(a).unwrap(), proto::UiAction::SetChoice(2));
        let a = UiActionDto {
            kind: UiActionKind::SetText,
            text: Some("hi".into()),
            ..none()
        };
        assert_eq!(ok(a).unwrap(), proto::UiAction::SetText("hi".into()));
        let a = UiActionDto {
            kind: UiActionKind::SetPosition,
            at: Some(LatLonDto { lat: 1.0, lon: 2.0 }),
            ..none()
        };
        assert_eq!(
            ok(a).unwrap(),
            proto::UiAction::SetPosition(proto::PickedPlace {
                at: proto::LatLon {
                    lat_deg: 1.0,
                    lon_deg: 2.0
                },
                name: None,
            })
        );
        let a = UiActionDto {
            kind: UiActionKind::SetPosition,
            at: Some(LatLonDto { lat: 1.0, lon: 2.0 }),
            name: Some("Bay".into()),
            ..none()
        };
        let proto::UiAction::SetPosition(p) = ok(a).unwrap() else {
            panic!("not a position")
        };
        assert_eq!(p.name.as_deref(), Some("Bay"));
        // A greyed-out node, and the name of a place.
        let place = proto::UiNode::new(
            "p",
            proto::UiKind::Position {
                label: "To".into(),
                at: None,
                name: Some("Bay".into()),
            },
            vec![],
        );
        let tree = proto::UiNode::new("r", proto::UiKind::Column, vec![place]).with_off("Later");
        let d = ui_node_dto(&tree);
        assert_eq!(d.off.as_deref(), Some("Later"));
        assert_eq!(d.children[0].off, None);
        assert_eq!(d.children[0].place_name.as_deref(), Some("Bay"));
        // A box may cross 180 degrees (west above east); south above north
        // or off the globe is refused.
        let boxed = |s: f64, w: f64, n: f64, e: f64| UiActionDto {
            kind: UiActionKind::SetArea,
            area: Some(GeoBoxDto {
                south: s,
                west: w,
                north: n,
                east: e,
            }),
            ..none()
        };
        assert_eq!(
            ok(boxed(-1.0, 179.0, 1.0, -179.0)).unwrap(),
            proto::UiAction::SetArea(proto::GeoBox {
                south_deg: -1.0,
                west_deg: 179.0,
                north_deg: 1.0,
                east_deg: -179.0
            })
        );
        for bad in [
            boxed(2.0, 0.0, 1.0, 1.0),
            boxed(0.0, 0.0, 91.0, 1.0),
            boxed(0.0, -181.0, 1.0, 1.0),
            boxed(f64::NAN, 0.0, 1.0, 1.0),
            UiActionDto {
                kind: UiActionKind::SetArea,
                ..none()
            },
        ] {
            assert_eq!(ok(bad).unwrap_err().kind, BridgeErrorKind::InvalidInput);
        }
        // The new widgets reach the app with their fields.
        let tree = proto::UiNode::new(
            "r",
            proto::UiKind::Column,
            vec![
                proto::UiNode::new(
                    "a",
                    proto::UiKind::Area {
                        label: "Box".into(),
                        at: Some(proto::GeoBox {
                            south_deg: 1.0,
                            west_deg: 179.0,
                            north_deg: 2.0,
                            east_deg: -179.0,
                        }),
                    },
                    vec![],
                ),
                proto::UiNode::new(
                    "t",
                    proto::UiKind::DataTable {
                        columns: vec!["x".into()],
                        rows: vec![vec![
                            proto::Cell::Number(2.0, proto::Quantity::SpeedMps),
                            proto::Cell::Time(5),
                            proto::Cell::Position(proto::LatLon {
                                lat_deg: 1.0,
                                lon_deg: 2.0,
                            }),
                            proto::Cell::Text("hi".into()),
                        ]],
                    },
                    vec![],
                ),
                proto::UiNode::new(
                    "c",
                    proto::UiKind::DataChart {
                        kind: proto::ChartKind::Line,
                        x: proto::Axis::Time,
                        y: proto::Quantity::HeightM,
                        series: vec![],
                    },
                    vec![],
                ),
            ],
        );
        let d = ui_node_dto(&tree);
        let area = &d.children[0];
        assert_eq!(area.kind, UiKindDto::Area);
        assert_eq!(area.area.unwrap().west, 179.0);
        let table = &d.children[1];
        assert_eq!(table.kind, UiKindDto::DataTable);
        let kinds: Vec<_> = table.cells[0].iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [
                UiCellKind::Number,
                UiCellKind::Time,
                UiCellKind::Position,
                UiCellKind::Text
            ]
        );
        assert_eq!(table.cells[0][0].quantity, Some(QuantityDto::SpeedMps));
        let chart = &d.children[2];
        assert_eq!(chart.kind, UiKindDto::DataChart);
        assert_eq!(chart.chart.as_ref().unwrap().y, Some(QuantityDto::HeightM));
        // The new permissions cross both ways.
        for p in [proto::Permission::FieldsRead, proto::Permission::ChartQuery] {
            assert_eq!(proto::Permission::from(PermissionDto::from(p)), p);
        }

        // Missing field, not a number, off the globe: invalid input.
        for bad in [
            UiActionDto {
                kind: UiActionKind::SetBool,
                ..none()
            },
            UiActionDto {
                kind: UiActionKind::SetNumber,
                number: Some(f64::NAN),
                ..none()
            },
            UiActionDto {
                kind: UiActionKind::SetPosition,
                at: Some(LatLonDto {
                    lat: 91.0,
                    lon: 0.0,
                }),
                ..none()
            },
        ] {
            assert_eq!(ok(bad).unwrap_err().kind, BridgeErrorKind::InvalidInput);
        }

        // Every plugin event becomes a plugins event with its fields. None
        // of them is a charts event.
        let ev = |e: PluginEvent| EngineEventDto::from(EngineEvent::Plugins(e));
        let d = ev(PluginEvent::StateChanged { id: "a.b".into() });
        assert_eq!(d.kind, EngineEventKind::Plugins);
        let p = d.plugin.unwrap();
        assert_eq!(
            (p.kind, p.plugin.as_deref()),
            (PluginEventKind::StateChanged, Some("a.b"))
        );
        let p = ev(PluginEvent::PanelChanged {
            id: "a.b".into(),
            panel: "main".into(),
        })
        .plugin
        .unwrap();
        assert_eq!(p.kind, PluginEventKind::PanelChanged);
        assert_eq!(p.panel.as_deref(), Some("main"));
        let p = ev(PluginEvent::LayerChanged {
            id: "a.b".into(),
            layer: "ring".into(),
        })
        .plugin
        .unwrap();
        assert_eq!(p.kind, PluginEventKind::LayerChanged);
        assert_eq!(p.layer.as_deref(), Some("ring"));
        let p = ev(PluginEvent::Notice(NoticeView {
            id: u64::MAX,
            plugin: "a.b".into(),
            plugin_name: "Rings".into(),
            title: "Hi".into(),
            text: "There".into(),
            level: proto::Level::Warning,
            sound: true,
            folded: 3,
        }))
        .plugin
        .unwrap();
        let n = p.notice.unwrap();
        assert_eq!(p.kind, PluginEventKind::Notice);
        // Ids cross as i64 with the same bits.
        assert_eq!(n.id as u64, u64::MAX);
        assert_eq!(n.level, PluginLevelDto::Warning);
        assert_eq!(
            (n.sound, n.folded, n.plugin_name.as_str()),
            (true, 3, "Rings")
        );
        assert_eq!(
            ev(PluginEvent::DraftsChanged).plugin.unwrap().kind,
            PluginEventKind::DraftsChanged
        );
        let id = uuid::Uuid::from_u128(5);
        let p = ev(PluginEvent::DraftFromPress { draft: id })
            .plugin
            .unwrap();
        assert_eq!(p.kind, PluginEventKind::DraftFromPress);
        assert_eq!(p.draft, Some(id.to_string()));
        let p = ev(PluginEvent::DraftToSave { draft: id }).plugin.unwrap();
        assert_eq!(p.kind, PluginEventKind::DraftToSave);
        assert_eq!(p.draft, Some(id.to_string()));
        let p = ev(PluginEvent::PickFile {
            plugin: "a.b".into(),
            req: 7,
            title: "Pick".into(),
            extensions: vec!["gpx".into()],
        })
        .plugin
        .unwrap();
        assert_eq!(p.kind, PluginEventKind::PickFile);
        assert_eq!((p.req, p.title.as_deref()), (Some(7), Some("Pick")));
        assert_eq!(p.extensions, ["gpx"]);
        let p = ev(PluginEvent::HostRestarted {
            names: vec!["a.b".into()],
        })
        .plugin
        .unwrap();
        assert_eq!(p.kind, PluginEventKind::HostRestarted);
        assert_eq!(p.names, ["a.b"]);

        // The settings of a plugin row and the install screen.
        let info = dhruva_engine::PluginInfo {
            id: "a.b".into(),
            name: "Rings".into(),
            icon: Some("wind".into()),
            version: "1.2.3".into(),
            author: "Me".into(),
            licence: "MIT".into(),
            signed: true,
            key_fingerprint: Some("aaaa bbbb".into()),
            state: PluginState::Stopped {
                reason: "It crashed".into(),
            },
            permissions: vec![(proto::Permission::Network, "Gets data".into(), false)],
            memory_bytes: 5,
            storage_used_bytes: 6,
            storage_bytes: 7,
            built_in: false,
            host: dhruva_engine::HostKind::Other,
            notices_muted: true,
        };
        let d = PluginInfoDto::from(info);
        assert_eq!(d.state, PluginStateDto::Stopped);
        assert_eq!(d.state_reason.as_deref(), Some("It crashed"));
        assert_eq!(d.permissions[0].permission, PermissionDto::Network);
        assert!(!d.permissions[0].granted);
        assert_eq!(d.host, PluginHostDto::Other);
        assert!(d.notices_muted);
        assert_eq!(d.icon.as_deref(), Some("wind"));

        let manifest = dhruva_engine::plugins::package::Manifest {
            id: "a.b".into(),
            name: "Rings".into(),
            version: "1.2.3".parse().unwrap(),
            api: "0.2.0".parse().unwrap(),
            author: "Me".into(),
            licence: "MIT".into(),
            source: None,
            description: "Rings".into(),
            icon: Some("fork".into()),
            permissions: vec![(proto::Permission::Position, "Where you are".into())],
            hosts: vec![
                HostRule::Exact("api.example.org".into()),
                HostRule::Wildcard("noaa.gov".into()),
            ],
            memory_bytes: 1,
            storage_bytes: 2,
            files: Default::default(),
        };
        let offer = dhruva_engine::InstallOffer {
            token: u64::MAX - 1,
            manifest,
            signature: Signature::Unsigned,
            trust: Trust::DifferentKey,
            new_permissions: vec![proto::Permission::Position],
            new_hosts: vec![HostRule::Wildcard("noaa.gov".into())],
            memory_raised_from_bytes: Some(64 << 20),
            storage_raised_from_bytes: None,
            position_and_network: true,
        };
        let d = InstallOfferDto::from(offer);
        assert_eq!(d.token as u64, u64::MAX - 1);
        assert_eq!(d.trust, TrustDto::DifferentKey);
        assert_eq!(d.manifest.hosts, ["api.example.org", "*.noaa.gov"]);
        assert_eq!(d.new_hosts, ["*.noaa.gov"]);
        assert_eq!(d.new_permissions, [PermissionDto::Position]);
        assert_eq!(d.memory_raised_from_bytes, Some(64 << 20));
        assert_eq!(d.storage_raised_from_bytes, None);
        assert_eq!(d.key_fingerprint, None);
        assert_eq!(d.manifest.version, "1.2.3");
        assert_eq!(d.manifest.icon.as_deref(), Some("fork"));
        assert!(d.position_and_network);

        // A draft hash is exactly 32 bytes.
        assert!(hash_of_draft(vec![0; 31]).is_err());
        assert!(hash_of_draft(vec![0; 33]).is_err());
        assert_eq!(hash_of_draft(vec![7; 32]).unwrap(), [7u8; 32]);
    }

    #[test]
    fn permission_dtos_map_both_ways() {
        for p in [
            proto::Permission::Position,
            proto::Permission::RoutesRead,
            proto::Permission::Notices,
            proto::Permission::Propose,
            proto::Permission::Files,
            proto::Permission::Network,
        ] {
            assert_eq!(proto::Permission::from(PermissionDto::from(p)), p);
        }
    }

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    /// Run a future to its end on this thread. Hang guard only.
    fn block_on<T>(fut: impl std::future::Future<Output = T>) -> T {
        struct Unpark(std::thread::Thread);
        impl std::task::Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = std::task::Context::from_waker(&waker);
        let mut fut = std::pin::pin!(fut);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            if let std::task::Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
                return v;
            }
            assert!(std::time::Instant::now() < end, "hang guard");
            std::thread::park_timeout(std::time::Duration::from_secs(1));
        }
    }

    /// Plugin tiles run on a pool of their own: while both its threads are
    /// stuck, chart tiles on flutter_rust_bridge's shared pool still finish,
    /// and a plugin tile waits in a queue, never on a bridge thread. Counted,
    /// not timed (the time-outs are hang guards).
    #[test]
    fn stuck_plugin_tiles_never_hold_the_chart_tile_pool() {
        use flutter_rust_bridge::BaseThreadPool;
        let (e, dir) = open_test_engine();
        let hang = std::time::Duration::from_secs(60);

        let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let (entered_tx, entered_rx) = mpsc::channel::<String>();
        let done = Arc::new(AtomicUsize::new(0));
        let mut waiting = Vec::new();
        for _ in 0..3 {
            let gate = gate.clone();
            let entered = entered_tx.clone();
            let done = done.clone();
            let rx = e
                .start_plugin_tile("p".into(), "l".into(), 3, 1, 1, 1.0, move || {
                    let name = std::thread::current().name().unwrap_or("").to_string();
                    entered.send(name).unwrap();
                    let (m, c) = &*gate;
                    let mut open = m.lock().unwrap();
                    while !*open {
                        open = c.wait_timeout(open, hang).unwrap().0;
                    }
                    done.fetch_add(1, Ordering::SeqCst);
                })
                .unwrap();
            waiting.push(rx);
        }
        // Two jobs started, on threads of the plugin pool; the third waits.
        let first = entered_rx.recv_timeout(hang).unwrap();
        let second = entered_rx.recv_timeout(hang).unwrap();
        for n in [&first, &second] {
            assert!(n.starts_with("dhruva-plugin-tile"), "ran on {n:?}");
        }
        assert!(entered_rx.try_recv().is_err(), "a third job started");
        // None of the three answers is ready.
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        for rx in &mut waiting {
            assert!(std::pin::Pin::new(rx).poll(&mut cx).is_pending());
        }

        // Chart tiles, on the bridge's own pool, finish meanwhile.
        let (chart_tx, chart_rx) = mpsc::channel();
        for _ in 0..4 {
            let eng = e.engine.clone();
            let tx = chart_tx.clone();
            crate::frb_generated::FLUTTER_RUST_BRIDGE_HANDLER
                .thread_pool()
                .execute(move || {
                    let name = std::thread::current().name().unwrap_or("").to_string();
                    let png = eng.render_tile(3, 1, 1, ColourMode::Day).is_ok();
                    let vec = eng.vector_tile(3, 1, 1, 1.0).is_ok();
                    tx.send((name, png && vec)).unwrap();
                });
        }
        for _ in 0..4 {
            let (name, ok) = chart_rx.recv_timeout(hang).unwrap();
            assert!(ok);
            assert!(!name.starts_with("dhruva-plugin-tile"), "chart on {name:?}");
        }
        assert_eq!(done.load(Ordering::SeqCst), 0);

        // Let go: all three finish, and (no plugin layer is there) answer
        // with nothing.
        {
            let (m, c) = &*gate;
            *m.lock().unwrap() = true;
            c.notify_all();
        }
        for rx in waiting {
            let r = block_on(rx).expect("the worker answered");
            assert_eq!(r.unwrap(), None);
        }
        assert_eq!(done.load(Ordering::SeqCst), 3);
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Too many plugin tiles at once is an error the app can retry, never
    /// an empty tile it might keep.
    #[test]
    fn a_full_plugin_tile_queue_is_an_error_not_an_empty_tile() {
        let (e, dir) = open_test_engine();
        let hang = std::time::Duration::from_secs(60);
        let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let (entered_tx, entered_rx) = mpsc::channel::<()>();
        let mut held = Vec::new();
        let mut refused = 0;
        let submit = |held: &mut Vec<_>, refused: &mut usize| {
            let gate = gate.clone();
            let entered = entered_tx.clone();
            match e.start_plugin_tile("p".into(), "l".into(), 3, 1, 1, 1.0, move || {
                let _ = entered.send(());
                let (m, c) = &*gate;
                let mut open = m.lock().unwrap();
                while !*open {
                    open = c.wait_timeout(open, hang).unwrap().0;
                }
            }) {
                Ok(rx) => held.push(rx),
                Err(err) => {
                    assert_eq!(err.kind, BridgeErrorKind::InvalidInput);
                    *refused += 1;
                }
            }
        };
        // Both threads busy first, so the queue is empty and counts exactly.
        for _ in 0..PLUGIN_TILE_WORKERS {
            submit(&mut held, &mut refused);
        }
        for _ in 0..PLUGIN_TILE_WORKERS {
            entered_rx.recv_timeout(hang).unwrap();
        }
        for _ in 0..(PLUGIN_TILE_QUEUE + 3) {
            submit(&mut held, &mut refused);
        }
        assert_eq!(held.len(), PLUGIN_TILE_WORKERS + PLUGIN_TILE_QUEUE);
        assert_eq!(refused, 3);
        {
            let (m, c) = &*gate;
            *m.lock().unwrap() = true;
            c.notify_all();
        }
        for rx in held {
            assert_eq!(block_on(rx).unwrap().unwrap(), None);
        }
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn staging_is_empty(dir: &std::path::Path) -> bool {
        std::fs::read_dir(dir.join(PLUGIN_STAGING)).map_or(true, |mut d| d.next().is_none())
    }

    #[test]
    fn plugin_calls_without_a_host_answer_plainly() {
        let (e, dir) = open_test_engine();
        assert!(e.plugins().unwrap().is_empty());
        assert!(e.plugin_layers().unwrap().is_empty());
        assert!(e.drafts().is_empty());
        assert_eq!(e.plugin_panel("a.b".into(), "main".into()), None);
        assert!(e.plugin_panels().is_empty());
        assert_eq!(e.plugin_settings_schema("a.b".into()), None);
        assert_eq!(e.plugin_palette(ColourModeDto::Night).len(), 16 * 4);
        // With no host at all, plugins are "not available".
        let err = e.plugin_inspect(b"not a zip".to_vec()).unwrap_err();
        assert_eq!(err.kind, BridgeErrorKind::InvalidInput);
        assert!(staging_is_empty(&dir));
        drop(e);

        // With a host that is not there, the plugin store is open: a file
        // that is not a package is an error naming the problem, and leaves
        // nothing behind.
        let e = DhruvaEngine::open(
            dir.to_string_lossy().into_owned(),
            vec![],
            false,
            vec![],
            Some("/no/such/dhruva-plugin-host".into()),
        )
        .unwrap();
        let err = e.plugin_inspect(b"not a zip".to_vec()).unwrap_err();
        assert_eq!(err.kind, BridgeErrorKind::BadFile);
        assert!(staging_is_empty(&dir));
        // A hash of the wrong size never reaches the engine.
        let err = e
            .approve_draft(Uuid::new_v4().to_string(), vec![0; 5])
            .unwrap_err();
        assert_eq!(err.kind, BridgeErrorKind::InvalidInput);
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn import_errors_have_their_own_kinds() {
        use std::io;
        let k = |e: EngineError| BridgeError::from(e).kind;
        assert_eq!(
            k(ImportError::Cancelled.into()),
            BridgeErrorKind::ImportCancelled
        );
        assert_eq!(k(EngineError::ImportBusy), BridgeErrorKind::ImportBusy);
        assert_eq!(
            k(ImportError::NoRoom {
                need_bytes: 2,
                free_bytes: 1
            }
            .into()),
            BridgeErrorKind::ImportNoRoom
        );
        let io_err = BridgeError::from(EngineError::from(ImportError::Io {
            file: "a/b.kap".into(),
            source: io::Error::from(io::ErrorKind::NotFound),
        }));
        assert_eq!(io_err.kind, BridgeErrorKind::ImportBadFile);
        assert!(io_err.message.contains("a/b.kap"), "{}", io_err.message);
        assert_eq!(
            k(ImportError::BadName("..".into()).into()),
            BridgeErrorKind::ImportBadFile
        );
        assert_eq!(
            k(ImportError::BadIndex(3).into()),
            BridgeErrorKind::ImportFailed
        );
    }

    #[test]
    fn no_access_is_a_flag_not_a_text_match_in_dart() {
        let v = chart_errors(vec![
            (
                PathBuf::from("/sd/Charts"),
                format!("{NO_ACCESS_PREFIX}/sd/Charts"),
            ),
            (PathBuf::from("/c/a.kap"), "bad header".into()),
        ]);
        assert!(v[0].no_access);
        assert!(!v[1].no_access);
        assert_eq!(v[0].kind, ChartProblemDto::NoAccess);
        assert_eq!(v[1].kind, ChartProblemDto::Other);
    }

    #[test]
    fn a_pack_is_listed_by_its_title() {
        let mut p: Pack = serde_json::from_str(
            r#"{"id":"cgd-01","name":"Coast Guard District 1",
                "url":"https://x/a.zip","bytes":1,"unpacked_bytes":1}"#,
        )
        .unwrap();
        assert_eq!(PackDto::from(p.clone()).name, "Coast Guard District 1");
        p.title = Some("New England".into());
        assert_eq!(PackDto::from(p).name, "New England");
    }

    #[test]
    fn a_plan_says_which_picked_file_each_file_is() {
        let d = tempfile::tempdir().unwrap();
        let e = |n: &str| SourceEntry {
            rel_path: n.into(),
            size: 1,
            modified_ms: 1,
            doc: String::new(),
        };
        let p = dhruva_engine::import::plan_files(d.path(), vec![e("a.kap"), e("a.kap")], |_| {
            Ok(1 << 40)
        })
        .unwrap();
        let dto = ImportPlanDto::from(p);
        assert_eq!(dto.sources, [0, 1]);
        assert_eq!(dto.files[1].rel_path, "a (2).kap");
    }

    #[test]
    fn import_progress_reaches_the_event_dto() {
        let d = EngineEventDto::from(EngineEvent::ImportProgress {
            id: "x".into(),
            bytes_done: 5,
            bytes_total: 10,
        });
        assert_eq!(d.kind, EngineEventKind::ImportProgress);
        assert_eq!(
            d.import_progress,
            Some(ImportProgressDto {
                id: "x".into(),
                bytes_done: 5,
                bytes_total: 10
            })
        );
    }

    #[cfg(unix)]
    fn import_engine() -> (DhruvaEngine, tempfile::TempDir) {
        let dir = tempfile::TempDir::new().unwrap();
        let lib = dir.path().join("Charts");
        std::fs::create_dir_all(&lib).unwrap();
        let e = DhruvaEngine::open(
            dir.path().join("data").display().to_string(),
            vec![],
            false,
            vec![lib.display().to_string()],
            None,
        )
        .unwrap();
        (e, dir)
    }

    #[cfg(unix)]
    fn one_file_plan(e: &DhruvaEngine, dir: &tempfile::TempDir, size: u64) -> ImportPlanDto {
        e.import_plan(
            dir.path().join("Charts").display().to_string(),
            "Set".into(),
            "content://tree/1".into(),
            vec![SourceEntryDto {
                rel_path: "a.kap".into(),
                size: i64::try_from(size).unwrap(),
                modified_ms: 1,
                doc_uri: "content://doc/a".into(),
            }],
        )
        .unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn needs_bytes_is_the_shortfall_with_margin() {
        let mut p = ImportPlan {
            id: "i".into(),
            dest: PathBuf::from("/x"),
            staging: PathBuf::from("/y"),
            copy: vec![],
            sources: vec![],
            skipped: 2,
            done: vec![],
            total_bytes: 1_000_000_000,
            bytes: 1_000_000_000,
            free_bytes: 900_000_000,
            fits: false,
            source: String::new(),
            update: false,
        };
        let d = ImportPlanDto::from(p.clone());
        assert_eq!(
            d.needs_bytes,
            1_000_000_000 + margin_bytes(1_000_000_000) - 900_000_000
        );
        assert_eq!(d.skipped, 2);
        p.fits = true;
        assert_eq!(ImportPlanDto::from(p).needs_bytes, 0);
    }

    #[cfg(unix)]
    #[test]
    fn plain_abort_leaves_a_running_import_alone() {
        let (e, dir) = import_engine();
        let plan = one_file_plan(&e, &dir, 5);
        e.import_start(plan.id.clone()).unwrap();
        e.import_abort(plan.id.clone());
        let s = e.import_state().expect("still running");
        assert!(s.running);
        assert_eq!(s.id, plan.id);
        // End it the proper way.
        e.import_cancel(plan.id.clone()).unwrap();
        dhruva_engine::import_job::get(&plan.id).unwrap().finish();
        assert!(e.import_state().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn stopped_entries_are_the_journals() {
        let (e, dir) = import_engine();
        let plan = one_file_plan(&e, &dir, 5);
        e.import_start(plan.id.clone()).unwrap();
        e.import_stop(plan.id.clone()).unwrap();
        dhruva_engine::import_job::get(&plan.id).unwrap().finish();
        let entries = e.import_stopped_entries(plan.id.clone()).unwrap();
        assert_eq!(
            entries,
            vec![SourceEntryDto {
                rel_path: "a.kap".into(),
                size: 5,
                modified_ms: 1,
                doc_uri: "content://doc/a".into(),
            }]
        );
        let err = e.import_stopped_entries("nope".into()).unwrap_err();
        assert_eq!(err.kind, BridgeErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn a_plan_with_an_unknown_size_is_refused_whole() {
        let (e, dir) = import_engine();
        let entry = |p: &str, size: i64| SourceEntryDto {
            rel_path: p.into(),
            size,
            modified_ms: 1,
            doc_uri: format!("content://doc/{p}"),
        };
        let err = e
            .import_plan(
                dir.path().join("Charts").display().to_string(),
                "Set".into(),
                "content://tree/1".into(),
                vec![entry("a.kap", 5), entry("sub/b.kap", -1)],
            )
            .unwrap_err();
        assert_eq!(err.kind, BridgeErrorKind::ImportBadFile);
        assert_eq!(err.message, "Size unknown: sub/b.kap");
        assert!(e.library_sets().is_empty());
    }

    #[test]
    fn import_ended_reaches_event_dto() {
        let d = EngineEventDto::from(EngineEvent::ImportEnded {
            id: "x".into(),
            end: JobEnd::Done(PathBuf::from("/c/Set")),
        });
        assert_eq!(d.kind, EngineEventKind::ImportEnded);
        assert_eq!(
            d.import_end,
            Some(ImportEndDto {
                id: "x".into(),
                done: true,
                cancelled: false,
                why: None,
                dest: Some("/c/Set".into()),
            })
        );
        let d = EngineEventDto::from(EngineEvent::ImportEnded {
            id: "y".into(),
            end: JobEnd::Stopped(Some("a.kap: disk full".into())),
        });
        assert_eq!(
            d.import_end,
            Some(ImportEndDto {
                id: "y".into(),
                done: false,
                cancelled: false,
                why: Some("a.kap: disk full".into()),
                dest: None,
            })
        );
        let d = EngineEventDto::from(EngineEvent::ImportEnded {
            id: "z".into(),
            end: JobEnd::Stopped(None),
        });
        let e = d.import_end.unwrap();
        assert!(!e.done && !e.cancelled && e.why.is_none());
        let d = EngineEventDto::from(EngineEvent::ImportEnded {
            id: "w".into(),
            end: JobEnd::Cancelled,
        });
        let e = d.import_end.unwrap();
        assert!(!e.done && e.cancelled && e.why.is_none() && e.dest.is_none());
        // Other events carry no end.
        let d = EngineEventDto::from(EngineEvent::ChartsChanged);
        assert!(d.import_end.is_none());
    }

    #[test]
    fn plan_dto_has_totals_and_done_files() {
        let e = |n: &str, size: u64| SourceEntry {
            rel_path: n.into(),
            size,
            modified_ms: 1,
            doc: format!("content://doc/{n}"),
        };
        let p = ImportPlan {
            id: "i".into(),
            dest: PathBuf::from("/x"),
            staging: PathBuf::from("/y"),
            copy: vec![e("a.kap", 6), e("b.kap", 4)],
            sources: vec![0, 1],
            skipped: 0,
            done: vec![true, false],
            total_bytes: 10,
            bytes: 4,
            free_bytes: 1 << 40,
            fits: true,
            source: "content://tree/1".into(),
            update: false,
        };
        let d = ImportPlanDto::from(p);
        assert_eq!((d.total_bytes, d.bytes, d.done_files), (10, 4, 1));
        assert_eq!(d.files[1].doc_uri, "content://doc/b.kap");
    }

    #[cfg(unix)]
    #[test]
    fn import_state_dto_for_stopped_and_running() {
        use dhruva_engine::ImportState;
        use dhruva_engine::import::StoppedImport;
        use dhruva_engine::import_job::JobSnapshot;
        // Stopped: from what the journal says.
        let d = ImportStateDto::from_state(
            ImportState::Stopped(StoppedImport {
                id: "s1".into(),
                staging: PathBuf::from("/c/.importing-s1"),
                dest: PathBuf::from("/c/Big set"),
                update: true,
                source: "content://tree/9".into(),
                total_bytes: 100,
                done_bytes: 40,
                files: 5,
                files_done: 2,
            }),
            None,
        );
        assert_eq!(
            d,
            ImportStateDto {
                id: "s1".into(),
                name: "Big set".into(),
                running: false,
                bytes_done: 40,
                bytes_total: 100,
                files_done: 2,
                files_total: 5,
                source: "content://tree/9".into(),
                update: true,
            }
        );
        // Running: from the live job's numbers; the plan gives source and
        // whether it is an update.
        let (e, dir) = import_engine();
        let plan = one_file_plan(&e, &dir, 5);
        e.import_start(plan.id.clone()).unwrap();
        let d = e.import_state().expect("a running import");
        assert!(d.running);
        assert_eq!(d.id, plan.id);
        assert_eq!(d.name, "Set");
        assert_eq!(d.source, "content://tree/1");
        assert!(!d.update);
        assert_eq!((d.bytes_done, d.bytes_total), (0, 5));
        assert_eq!((d.files_done, d.files_total), (0, 1));
        // A snapshot maps field for field, and bytes never pass the total.
        let d = ImportStateDto::from_state(
            ImportState::Running {
                id: "r".into(),
                dest: PathBuf::from("/c/Run"),
                snapshot: JobSnapshot {
                    bytes_done: 12,
                    bytes_total: 10,
                    files_done: 3,
                    files_total: 4,
                    ending: false,
                },
            },
            Some(("content://t".into(), true)),
        );
        assert_eq!(
            (
                d.running,
                d.bytes_done,
                d.bytes_total,
                d.files_done,
                d.files_total
            ),
            (true, 10, 10, 3, 4)
        );
        assert_eq!((d.source.as_str(), d.update), ("content://t", true));
        // Ends by the old way: cancel, finish.
        e.import_cancel(plan.id.clone()).unwrap();
        dhruva_engine::import_job::get(&plan.id).unwrap().finish();
        assert!(e.import_state().is_none());
    }

    fn job(phase: dhruva_engine::JobPhase) -> dhruva_engine::DownloadJob {
        dhruva_engine::DownloadJob {
            id: "j1".into(),
            source_id: "openseamap".into(),
            pack_id: "baltic-kap".into(),
            name: "OpenSeaMap Baltic".into(),
            phase,
            failed_detail: None,
            done_bytes: 10,
            total_bytes: 100,
            counts: None,
            no_room: None,
            is_update: false,
            only_unpack_left: false,
            kept_after_cancel: false,
            waiting_for_scan: false,
        }
    }

    #[test]
    fn download_event_maps() {
        use dhruva_engine::{JobPhase, PauseWhy};
        let d = EngineEventDto::from(EngineEvent::Download(job(JobPhase::Paused(
            PauseWhy::Metered,
        ))));
        assert_eq!(d.kind, EngineEventKind::Download);
        assert!(d.fix.is_none() && d.anchor.is_none() && d.mob.is_none());
        let j = d.download.expect("a Download event carries its job");
        assert_eq!(j.id, "j1");
        assert_eq!(j.source_id, "openseamap");
        assert_eq!(j.pack_id, "baltic-kap");
        assert_eq!(j.name, "OpenSeaMap Baltic");
        assert_eq!(j.phase, JobPhaseDto::Paused);
        assert_eq!(j.pause_why, Some(PauseWhyDto::Metered));
        assert_eq!(j.failed_why, None);
        assert_eq!((j.done_bytes, j.total_bytes), (10, 100));

        let j = DownloadJobDto::from(job(JobPhase::Failed("Download damaged: a.kap".into())));
        assert_eq!(j.phase, JobPhaseDto::Failed);
        assert_eq!(j.pause_why, None);
        assert_eq!(j.failed_why.as_deref(), Some("Download damaged: a.kap"));
        assert_eq!(j.failed_detail, None);
        let mut why = job(JobPhase::Failed("Download damaged. Try again.".into()));
        why.failed_detail = Some("a.kap: bad CRC".into());
        let why = DownloadJobDto::from(why);
        assert_eq!(why.failed_detail.as_deref(), Some("a.kap: bad CRC"));

        assert_eq!(j.counts, None);
        assert_eq!(j.no_room, None);
        assert!(!j.is_update);
        let mut upd = job(JobPhase::Paused(PauseWhy::Metered));
        upd.is_update = true;
        assert!(DownloadJobDto::from(upd).is_update);
        assert!(!DownloadJobDto::from(job(JobPhase::Queued)).waiting_for_scan);
        let mut held = job(JobPhase::Queued);
        held.waiting_for_scan = true;
        assert!(DownloadJobDto::from(held).waiting_for_scan);
        let mut whole = job(JobPhase::Paused(PauseWhy::NoRoom));
        whole.only_unpack_left = true;
        assert!(DownloadJobDto::from(whole).only_unpack_left);
        assert!(!DownloadJobDto::from(job(JobPhase::Failed("Cancelled".into()))).kept_after_cancel);
        let mut kept = job(JobPhase::Failed("Cancelled, but...".into()));
        kept.kept_after_cancel = true;
        assert!(DownloadJobDto::from(kept).kept_after_cancel);
        let mut full = job(JobPhase::Paused(PauseWhy::NoRoom));
        full.no_room = Some(dhruva_engine::NoRoom {
            need_bytes: 2_000,
            free_bytes: 500,
        });
        let r = DownloadJobDto::from(full).no_room.expect("room carried");
        assert_eq!((r.need_bytes, r.free_bytes), (2_000, 500));
        let mut done = job(JobPhase::Done);
        done.counts = Some(dhruva_engine::DoneCounts {
            added: 300,
            skipped: 2,
            cancelled: vec!["US2EC03M".into()],
            unreadable: 1,
            unreadable_files: vec!["L16-8-16_16.kap: bad header".into()],
            bytes: 1_600_000_000,
        });
        let c = DownloadJobDto::from(done).counts.expect("counts carried");
        assert_eq!((c.added, c.skipped, c.unreadable), (300, 2, 1));
        assert_eq!(c.unreadable_files, ["L16-8-16_16.kap: bad header"]);
        assert_eq!(c.bytes, 1_600_000_000);
        assert_eq!(c.cancelled, ["US2EC03M"]);

        for (p, want) in [
            (JobPhase::Queued, JobPhaseDto::Queued),
            (JobPhase::Downloading, JobPhaseDto::Downloading),
            (JobPhase::Unpacking, JobPhaseDto::Unpacking),
            (JobPhase::Committing, JobPhaseDto::Committing),
            (JobPhase::Done, JobPhaseDto::Done),
        ] {
            let j = DownloadJobDto::from(job(p));
            assert_eq!(j.phase, want);
            assert!(j.pause_why.is_none() && j.failed_why.is_none());
        }
        for (w, want) in [
            (PauseWhy::User, PauseWhyDto::User),
            (PauseWhy::NoInternet, PauseWhyDto::NoInternet),
            (PauseWhy::NoAnswer, PauseWhyDto::NoAnswer),
            (PauseWhy::Metered, PauseWhyDto::Metered),
            (PauseWhy::Changed, PauseWhyDto::Changed),
            (PauseWhy::Restarted, PauseWhyDto::Restarted),
            (PauseWhy::TimedOut, PauseWhyDto::TimedOut),
            (PauseWhy::NoRoom, PauseWhyDto::NoRoom),
            (PauseWhy::ServiceRefused, PauseWhyDto::ServiceRefused),
        ] {
            let j = DownloadJobDto::from(job(JobPhase::Paused(w)));
            assert_eq!(j.pause_why, Some(want));
        }

        // Other events carry no job.
        assert!(
            EngineEventDto::from(EngineEvent::ChartsChanged)
                .download
                .is_none()
        );
    }

    #[test]
    fn download_event_reaches_the_stream() {
        // A Download event goes through the forwarding thread like any
        // other: it must not end the stream that carries Fix, Anchor, MOB.
        let (tx, rx) = std::sync::mpsc::channel();
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        forward_events(std::thread::Builder::new(), rx, move |ev| {
            out_tx.send(ev).is_ok()
        })
        .unwrap();
        tx.send(EngineEvent::Download(job(dhruva_engine::JobPhase::Queued)))
            .unwrap();
        tx.send(EngineEvent::ChartsChanged).unwrap();
        drop(tx);
        let got: Vec<_> = out_rx.iter().map(|e| e.kind).collect();
        assert_eq!(
            got,
            vec![EngineEventKind::Download, EngineEventKind::ChartsChanged]
        );
    }

    #[test]
    fn download_event_encodes() {
        // The generated encoder once had no arm for Download and panicked;
        // that panic would end the stream that carries Fix, Anchor and MOB.
        use crate::frb_generated::SseEncode;
        use dhruva_engine::{JobPhase, PauseWhy};
        for p in [
            JobPhase::Downloading,
            JobPhase::Paused(PauseWhy::NoRoom),
            JobPhase::Failed("Bad archive: a.7z".into()),
        ] {
            let mut ser = flutter_rust_bridge::for_generated::SseSerializer::new();
            EngineEventDto::from(EngineEvent::Download(job(p))).sse_encode(&mut ser);
        }
    }

    #[test]
    fn tile_dto_says_whether_to_keep_it() {
        use dhruva_engine::Drawn;
        let d = TileDto::from(Drawn {
            png: vec![1],
            complete: false,
        });
        assert_eq!((d.png, d.complete), (vec![1], false));
        assert_eq!(
            tile_dto(Drawn {
                png: None,
                complete: false
            }),
            None
        );
        assert_eq!(
            tile_dto(Drawn {
                png: Some(vec![2]),
                complete: true
            }),
            Some(TileDto {
                png: vec![2],
                complete: true
            })
        );
    }

    #[test]
    fn search_places_gives_at_most_six_with_their_areas() {
        let (e, dir) = open_test_engine();
        let found = e.search_places("Mumbai".into());
        assert_eq!(found[0].name, "Mumbai");
        assert_eq!(found[0].within, "Maharashtra, India");
        assert_eq!(found[0].area.west_deg, found[0].area.east_deg);
        assert_eq!(e.search_places("san".into()).len(), 6);
        assert!(e.search_places("".into()).is_empty());
        drop(e);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn error_kinds_map() {
        let b = BridgeError::from;
        let e = b(EngineError::NoInternet);
        assert_eq!(e.kind, BridgeErrorKind::NoInternet);
        assert_eq!(e.message, "No internet connection.");
        let e = b(EngineError::NoAnswer);
        assert_eq!(e.kind, BridgeErrorKind::NoAnswer);
        assert_eq!(e.message, "The server stopped responding. Try again.");
        let e = b(EngineError::Unreachable("CONNECT proxy failed".into()));
        assert_eq!(e.kind, BridgeErrorKind::Unreachable);
        assert_eq!(e.message, "CONNECT proxy failed");
        let e = b(EngineError::Server(
            "Server not reachable: example.org".into(),
        ));
        assert_eq!(e.kind, BridgeErrorKind::ServerError);
        assert_eq!(e.message, "Server not reachable: example.org");
        let e = b(EngineError::NoRoom {
            need_bytes: 2,
            free_bytes: 1,
        });
        assert_eq!(e.kind, BridgeErrorKind::NoRoom);
        assert!(e.message.contains("2 bytes needed"), "{}", e.message);
        let e = b(EngineError::BadArchive("Bad archive: a.7z".into()));
        assert_eq!(e.kind, BridgeErrorKind::BadArchive);
        assert_eq!(e.message, "Bad archive: a.7z");
        let e = b(EngineError::ReplaceNeeded("OpenSeaMap Baltic".into()));
        assert_eq!(e.kind, BridgeErrorKind::ReplaceNeeded);
        assert_eq!(e.message, "OpenSeaMap Baltic");
        let e = b(EngineError::MeteredUpdate);
        assert_eq!(e.kind, BridgeErrorKind::MeteredUpdate);
        assert_eq!(e.message, "Updates download on Wi-Fi only.");
        for m in ["Already installing", "Already in Downloads."] {
            let e = b(EngineError::Busy(m.into()));
            assert_eq!(e.kind, BridgeErrorKind::Busy);
            assert_eq!(e.message, m);
        }
        // The import kinds are unchanged.
        assert_eq!(b(EngineError::ImportBusy).kind, BridgeErrorKind::ImportBusy);
    }

    #[test]
    fn download_dtos_map() {
        use dhruva_download::sources::{ArchiveKind, Format, Pack, Source};
        let pack = Pack {
            id: "fiji-kap".into(),
            name: "Fiji".into(),
            title: None,
            url: "https://example.org/fiji.7z".into(),
            bytes: 5,
            unpacked_bytes: 9,
            edition: Some("2026-11".into()),
            bbox_deg: Some([170.0, -20.0, -170.0, -10.0]),
            bbox_approx: true,
            region: Some("fiji".into()),
            kind: Some("state pack".into()),
        };
        let src = Source {
            id: "openseamap".into(),
            name: "OpenSeaMap".into(),
            publisher: "OpenSeaMap".into(),
            home: "https://openseamap.org".into(),
            format: Format::Kap,
            archive: ArchiveKind::SevenZ,
            official: false,
            planning_only: true,
            licence: "CC BY-SA 2.0".into(),
            licence_url: "https://example.org/licence".into(),
            attribution: Some("© OpenSeaMap".into()),
            warning: Some("Not for navigation".into()),
            keep: vec![],
            max_ratio: 10,
            needs_reader: false,
            rename: vec![],
            packs: vec![
                pack.clone(),
                Pack {
                    bbox_deg: None,
                    ..pack
                },
            ],
        };
        let list = dhruva_download::sources::SourceList {
            schema: 1,
            list_version: 3,
            as_of: Some("2026-12-23".into()),
            sources: vec![src],
        };
        let all = sources_dto(list);
        let s = all.into_iter().next().unwrap();
        assert_eq!(s.list_date.as_deref(), Some("2026-12-23"));
        assert_eq!(s.packs[0].kind.as_deref(), Some("state pack"));
        assert_eq!(s.id, "openseamap");
        assert_eq!(s.format, SourceFormatDto::Kap);
        assert!(s.planning_only && !s.official);
        assert_eq!(s.attribution.as_deref(), Some("© OpenSeaMap"));
        assert_eq!(s.warning.as_deref(), Some("Not for navigation"));
        let p = &s.packs[0];
        assert_eq!((p.bytes, p.unpacked_bytes), (5, 9));
        assert_eq!(p.edition.as_deref(), Some("2026-11"));
        assert_eq!(p.region.as_deref(), Some("fiji"));
        assert!(p.bbox_approx);
        let bb = p.bbox.as_ref().unwrap();
        // Crosses 180°: west > east is kept as it is.
        assert_eq!(
            (bb.west_deg, bb.south_deg, bb.east_deg, bb.north_deg),
            (170.0, -20.0, -170.0, -10.0)
        );
        assert!(s.packs[1].bbox.is_none());

        let c = PackCheckDto::from(dhruva_engine::PackCheck {
            length: 1,
            unpacked_bytes: 2,
            free_bytes: 3,
            need_bytes: 4,
            fits: true,
            dest_name: "OpenSeaMap Fiji".into(),
            replaces: Some("OpenSeaMap Fiji".into()),
        });
        assert_eq!(
            (c.length, c.unpacked_bytes, c.free_bytes, c.need_bytes),
            (1, 2, 3, 4)
        );
        assert!(c.fits);
        assert_eq!(c.replaces.as_deref(), Some("OpenSeaMap Fiji"));

        let installed = dhruva_engine::InstalledPack {
            folder: PathBuf::from("/charts/OpenSeaMap Fiji"),
            source_id: "openseamap".into(),
            pack_id: "fiji-kap".into(),
            edition: Some("2026-11".into()),
            attribution: Some("© OpenSeaMap".into()),
            licence: "CC BY-SA 2.0".into(),
        };
        let u = PackUpdateDto::from(dhruva_engine::downloads::PackUpdate {
            pack: installed,
            newer: false,
            length: 0,
            error: Some("Not listed".into()),
        });
        assert_eq!(u.pack.folder, "/charts/OpenSeaMap Fiji");
        assert_eq!(u.pack.licence, "CC BY-SA 2.0");
        assert!(!u.newer);
        assert_eq!(u.error.as_deref(), Some("Not listed"));
    }

    // The end-to-end test hook (`open_for_e2e_tests`).

    /// A chart source list with one MBTiles pack at `url`.
    fn e2e_list(url: &str) -> String {
        format!(
            r#"{{"schema": 1, "list_version": 1, "sources": [{{
                "id": "e2e", "name": "E2E test charts", "publisher": "Dhruva tests",
                "home": "https://github.com/sunayg/dhruva-nav", "format": "mbtiles",
                "archive": "none", "licence": "GPL-3.0-or-later",
                "licence_url": "https://www.gnu.org/licenses/gpl-3.0.html",
                "keep": ["*.mbtiles"],
                "packs": [{{"id": "e2e-pack", "name": "E2E pack", "url": "{url}",
                    "bytes": 1234, "unpacked_bytes": 1234,
                    "bbox_deg": [15.0, 43.0, 16.0, 44.0], "region": "e2e"}}]
            }}]}}"#
        )
    }

    /// Answers one HEAD request on 127.0.0.1 with a length of 1234.
    fn head_server() -> String {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = s
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1234\r\nConnection: close\r\n\r\n");
        });
        format!("http://{addr}/e2e.mbtiles")
    }

    fn e2e_dirs() -> (tempfile::TempDir, String, String) {
        let dir = tempfile::TempDir::new().unwrap();
        let data = dir.path().join("data").to_string_lossy().into_owned();
        let lib = dir.path().join("Charts").to_string_lossy().into_owned();
        (dir, data, lib)
    }

    #[test]
    fn e2e_open_uses_the_given_list_and_a_loopback_server() {
        let (_dir, data, lib) = e2e_dirs();
        let url = head_server();
        let e = DhruvaEngine::open_for_e2e_tests(
            data,
            vec![],
            false,
            vec![lib],
            None,
            e2e_list(&url),
            0,
        )
        .unwrap();
        let ids: Vec<String> = e.chart_sources().into_iter().map(|s| s.id).collect();
        assert_eq!(ids, ["e2e"]);
        let c = e.check_pack("e2e".into(), "e2e-pack".into()).unwrap();
        assert_eq!(c.length, 1234);
    }

    #[test]
    fn plain_open_refuses_http() {
        // The app's own open never allows http, even to 127.0.0.1: the
        // built-in list has only https packs, and the client refuses http.
        let c = dhruva_download::http::Client::new();
        let e = c.head("http://127.0.0.1:1/e2e.mbtiles").unwrap_err();
        assert!(e.to_string().contains("https"), "{e}");
    }

    #[test]
    fn e2e_open_can_hold_the_first_scan() {
        // A large chart set's long first scan (#102), without the charts.
        let (_dir, data, lib) = e2e_dirs();
        let url = head_server();
        let e = DhruvaEngine::open_for_e2e_tests(
            data,
            vec![],
            false,
            vec![lib],
            None,
            e2e_list(&url),
            2,
        )
        .unwrap();
        let short = std::time::Duration::from_millis(500);
        assert!(!e.engine.wait_for_first_chart_scan(short));
        assert!(
            e.engine
                .wait_for_first_chart_scan(std::time::Duration::from_secs(10))
        );
    }

    #[test]
    fn e2e_open_refuses_a_broken_list() {
        let (_dir, data, lib) = e2e_dirs();
        let Err(e) =
            DhruvaEngine::open_for_e2e_tests(data, vec![], false, vec![lib], None, "{".into(), 0)
        else {
            panic!("a broken list opened");
        };
        assert_eq!(e.kind, BridgeErrorKind::InvalidInput);
    }

    #[test]
    fn plugin_jobs_and_their_events_cross() {
        use dhruva_engine::plugins::PluginEvent as E;
        use dhruva_engine::plugins::jobs::{JobState, JobView};
        for (e, kind) in [
            (E::JobsChanged, PluginEventKind::JobsChanged),
            (E::FieldsChanged, PluginEventKind::FieldsChanged),
        ] {
            assert_eq!(PluginEventDto::from(e).kind, kind);
        }
        let d = PluginJobDto::from(JobView {
            plugin: "org.a".into(),
            job: 7,
            panel: Some("main".into()),
            state: JobState::Stopping,
            fraction: Some(0.5),
            text: "Stopping…".into(),
            showed: false,
        });
        assert_eq!(
            d,
            PluginJobDto {
                plugin: "org.a".into(),
                job: 7,
                panel: Some("main".into()),
                state: PluginJobState::Stopping,
                fraction: Some(0.5),
                text: "Stopping…".into(),
                showed: false,
            }
        );
    }
}
