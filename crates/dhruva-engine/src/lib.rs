// SPDX-License-Identifier: GPL-3.0-or-later

pub mod anchor;
pub mod chart_features;
mod checkpoint;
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
pub mod mob;
mod mob_sidecar;
pub mod model;
pub mod motion;
pub mod nav_snapshot;
pub mod plugins;
pub mod position;
pub mod route_check;
mod safety_split;
mod safety_store;
pub(crate) mod signal;
pub mod store;
pub mod tides;
mod track_writer;
pub mod variation;

pub use anchor::{AnchorConfig, AnchorState, AnchorWatch};
pub use data_slot::DataStoreError;
pub use dhruva_charts::{ChartGroup, Drawn, GroupElement};
pub use dhruva_download::sources::SourceList;
pub use dhruva_s57::Prim;
pub use dhruva_tides::{Prediction, StationInfo, StationState};
pub use downloads::{
    DoneCounts, DownloadJob, InstalledPack, JobPhase, NoRoom, PackCheck, PauseWhy,
};
pub use drafts::{
    ALREADY_KNOWN, AiDraft, AiDraftData, AiDraftEnd, AiDraftRefused, Draft, DraftCheck, DraftData,
    DraftEnd, DraftKind, DraftSource, DraftSummary, FOLLOW_LIFETIME_MS, TOO_LARGE,
};
pub use engine::{
    CellSummary, ChartBand, ChartHere, ChartHereState, ChartObject, Clock, Cm93AreaInfo, Engine,
    EngineConfig, EngineEvent, GroupNotice, ImportState, MobClearReport, NO_ACCESS_PREFIX,
    ObjectAttribute, ObjectsAt, S52Symbol, ViewArea, ViewCoverage,
};
#[doc(hidden)]
pub use engine::{InstallPause, OpenHooks, TickStage};
pub use error::EngineError;
pub use follow::{FollowStatus, RouteFollower};
pub use gps_rate::{FixIntervalMeter, GpsRequest};
pub use gpx::{ExportSelection, GpxImportReport, GpxPreview, GpxSelection, PreviewItem};
pub use mob::{CauseState, Guidance, MarkOrigin, MobActive, MobCause, MobMark, MobState, SavedMob};
pub use model::{
    MAX_EXACT_MARKS, MarkItem, MarkView, MarksInView, Route, RouteSummary, Track, TrackPoint,
    TrackSummary, Waypoint,
};
pub use nav_snapshot::{FollowedRoute, NavSnapshot};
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
