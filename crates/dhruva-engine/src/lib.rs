// SPDX-License-Identifier: GPL-3.0-or-later

pub mod anchor;
mod chart_problem;
mod chart_tidy;
mod checkpoint;
mod colours;
mod data_slot;
pub mod downloads;
pub mod drafts;
pub mod engine;
pub mod error;
mod folder_order;
pub mod follow;
pub mod gps_rate;
pub mod gpx;
pub mod import;
pub mod import_job;
mod import_report;
pub mod mob;
mod mob_sidecar;
pub mod model;
pub mod motion;
pub mod places;
pub mod plugins;
pub mod position;
mod safety_split;
mod safety_store;
pub(crate) mod signal;
pub mod store;
mod tapped;
pub mod tides;
mod track_writer;
pub mod variation;

pub use anchor::{AnchorConfig, AnchorState, AnchorWatch};
pub use chart_problem::{ChartProblem, chart_problem};
pub use chart_tidy::ChartNotice;
pub use colours::{ColoursAsk, ColoursNow, HandColour, PlaceFrom};
pub use data_slot::{DataStoreCause, DataStoreError};
pub use dhruva_charts::Drawn;
pub use dhruva_core::SunEvent;
pub use dhruva_download::sources::SourceList;
pub use dhruva_s57::Prim;
pub use dhruva_tides::{Prediction, StationInfo, StationState, TideNow};
pub use downloads::{
    DoneCounts, DownloadJob, InstalledPack, JobPhase, NoRoom, PackCheck, PauseWhy,
};
pub use drafts::{Draft, DraftData, DraftKind, DraftSource, DraftSummary};
pub use engine::{
    CHART_EXPECTED_ZOOM, CellSummary, ChartBand, ChartCard, ChartHere, ChartHereState, ChartObject,
    Clock, Cm93AreaInfo, DepthRange, Engine, EngineConfig, EngineEvent, GroupNotice, ImportState,
    MobClearReport, MobClearTrack, NO_ACCESS_PREFIX, ObjectAttribute, ObjectsAt, S52Symbol,
    ViewArea, ViewCoverage,
};
#[doc(hidden)]
pub use engine::{InstallPause, OpenHooks, TickStage};
pub use error::EngineError;
pub use follow::{FollowStatus, RouteFollower};
pub use gps_rate::{FixIntervalMeter, GpsRequest};
pub use gpx::{ExportSelection, GpxImportReport, GpxPreview, GpxSelection, PreviewItem};
pub use import_report::ImportReport;
pub use mob::{CauseState, Guidance, MarkOrigin, MobActive, MobCause, MobMark, MobState, SavedMob};
pub use model::{
    MAX_EXACT_MARKS, MarkItem, MarkOrder, MarkView, MarksInView, Route, RouteSummary, Track,
    TrackPoint, TrackSummary, Waypoint,
};
pub use plugins::{
    HostKind, InstallOffer, InstallSource, InstalledPlugin, LayerPref, PluginInfo, PluginStore,
};
pub use position::{FixSource, PositionFix, SimConfig, Simulator};
#[doc(hidden)]
pub use safety_split::SplitStep;
pub use safety_store::SAFETY_FILE;
pub use store::Store;
pub use tides::TideSourceInfo;
pub use variation::{ModelInfo, ModelSource, Variation, VariationSource};
