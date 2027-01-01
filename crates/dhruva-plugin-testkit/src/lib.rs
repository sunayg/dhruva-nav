// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test kit for Dhruva plugin authors.
//!
//! Runs a plugin component **in-process**, with the real plugin host (the
//! same Wasmtime, limits and deadlines as the app) and fakes where the
//! engine would be: position, saved routes, marks and tracks, settings,
//! recorded network replies, a clock, and, for plugins written for stage 5,
//! `fields` and `chart-query`.
//!
//! ```ignore
//! use dhruva_plugin_testkit::{Kit, Permission};
//!
//! let wasm = Kit::read_wasm("target/plugins/my-plugin.wasm".as_ref())?;
//! let mut kit = Kit::builder(wasm)
//!     .permissions(&[Permission::Position])
//!     .fix(60.0, 5.0)
//!     .start()?;
//! kit.push_fix(60.1, 5.1)?;
//! let layer = kit.layer("rings").expect("the plugin drew its layer");
//! assert!(kit.problems().is_empty(), "{:?}", kit.problems());
//! ```
//!
//! The guide is in `docs/plugins/writing-a-plugin.md`.

pub mod chart;
pub mod checks;
pub mod clock;
pub mod fields;
pub mod folder;
mod forecasts;
pub mod geo;
mod jobs;
pub mod replies;
mod services;
mod session;
pub mod world;

pub use chart::ChartSet;
pub use clock::FakeClock;
pub use dhruva_plugin_protocol as protocol;
pub use dhruva_plugin_protocol::{
    Bbox, Call, CallOutput, Event, FaultKind, FieldQuantity, FixData, ForecastEvent, ForecastOffer,
    ForecastOffered, ForecastWant, LatLon, Permission, UiAction, Value,
};
pub use fields::PublishedField;
pub use replies::RecordedReplies;
pub use services::Services;
pub use session::{CallError, Kit, KitBuilder, KitError, PublishedDraft, Stamped, StartedJob};

/// The plugin host's `testkit` types: what the fake `chart-query` and
/// `fields` take and return.
pub use dhruva_plugin_host::testkit::{chart_query, fields as field_types};
