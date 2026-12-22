// SPDX-License-Identifier: GPL-3.0-or-later

pub mod anchor;
pub mod engine;
pub mod error;
pub mod follow;
pub mod gpx;
pub mod mob;
mod mob_sidecar;
pub mod model;
pub mod position;
#[allow(dead_code)] // the engine starts using it in a later task
mod safety_split;
#[allow(dead_code)] // the engine starts using it in a later task
mod safety_store;
pub(crate) mod signal;
pub mod store;
pub mod tides;
pub mod variation;

pub use anchor::{AnchorConfig, AnchorState, AnchorWatch};
pub use dhruva_s57::Prim;
pub use dhruva_tides::{Prediction, StationInfo, StationState};
pub use engine::{
    CellSummary, ChartHere, ChartHereState, ChartObject, Clock, Cm93AreaInfo, Engine, EngineConfig,
    EngineEvent, GroupNotice, MobClearReport, ObjectAttribute, ObjectsAt, S52Symbol, ViewArea,
};
#[doc(hidden)]
pub use engine::{InstallPause, TickStage};
pub use error::EngineError;
pub use follow::{FollowStatus, RouteFollower};
pub use gpx::{ExportSelection, GpxImportReport, GpxPreview, GpxSelection, PreviewItem};
pub use mob::{CauseState, Guidance, MarkOrigin, MobActive, MobCause, MobMark, MobState, SavedMob};
pub use model::{
    MAX_EXACT_MARKS, MarkItem, MarkView, MarksInView, Route, RouteSummary, Track, TrackPoint,
    TrackSummary, Waypoint,
};
pub use position::{FixSource, PositionFix, SimConfig, Simulator};
pub use safety_store::SAFETY_FILE;
pub use store::Store;
pub use tides::TideSourceInfo;
pub use variation::{ModelInfo, ModelSource, Variation, VariationSource};
