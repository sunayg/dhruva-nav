// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Guest SDK for writing Dhruva plugins (builds for `wasm32-wasip2`).
//!
//! The bindings are generated from the WIT package `dhruva:plugin@0.2.0`
//! (`crates/dhruva-plugin-api/wit`). A plugin implements [`Guest`] and calls
//! [`export_plugin!`]:
//!
//! ```ignore
//! use dhruva_plugin_sdk::prelude::*;
//!
//! struct MyPlugin;
//! impl Guest for MyPlugin { /* init, on_event, on_ui, run_command, run_job */ }
//! dhruva_plugin_sdk::export_plugin!(MyPlugin);
//! ```
//!
//! # Chart time and field events
//!
//! A plugin that asks for the `chart-time` or `fields-changed` event kinds
//! (in `wants`) is told of them through a second export, `time-guest`, one
//! call: `on_time_event`. [`export_plugin!`] gives your plugin one that does
//! nothing, so a plugin that does not care writes nothing more. To act on
//! the events, implement [`TimeGuest`] and export with
//! [`export_plugin_with_time!`] instead:
//!
//! ```ignore
//! impl TimeGuest for MyPlugin {
//!     fn on_time_event(e: TimeEvent) { /* ChartTimeChanged(ms), ChartTimeNow,
//!                                          FieldDropped(id), FieldReplaced(id),
//!                                          FieldsChanged */ }
//! }
//! dhruva_plugin_sdk::export_plugin_with_time!(MyPlugin);
//! ```
//!
//! Chart-time changes arrive as the latest only. Dropped and replaced
//! fields are kept in order, within limits (the engine holds at most 1,024
//! waiting, the oldest going first; a plugin's queue holds 64, the newest
//! being dropped past that); nothing is kept for a plugin that is not
//! running. A plugin that wants those kinds but has no `time-guest`
//! export is refused at load.
//!
//! # Forecasts
//!
//! One plugin can ask for a forecast and another supply it, and neither
//! knows the other. Both are told through a third export, `forecast-guest`,
//! one call: `on_forecast_event`. Implement [`ForecastGuest`] and export with
//! [`export_plugin_with_forecasts!`] (or
//! [`export_plugin_with_time_and_forecasts!`] if you implement both).
//!
//! The one that asks needs the `fields-read` permission:
//!
//! ```ignore
//! let ask = forecasts::ask(&forecasts::Want { area, from_ms, to_ms,
//!     quantities: vec![fields::FieldQuantity::WindMps] })?;
//!
//! impl ForecastGuest for Asker {
//!     fn on_forecast_event(e: ForecastEvent) {
//!         match e {
//!             // Show them. After a press, in `on_ui`:
//!             // `forecasts::get(info.ask, &offer.id)`.
//!             ForecastEvent::Offers(info) => {}
//!             ForecastEvent::Progress((fraction, text)) => {}
//!             // The data is in the field store.
//!             ForecastEvent::Done => {}
//!             ForecastEvent::Stopped | ForecastEvent::Failed(_) => {}
//!             ForecastEvent::Asked(_) => {}
//!         }
//!     }
//! }
//! ```
//!
//! The one that supplies lists `EventKind::ForecastAsked` in `wants` and
//! offers jobs with `is_job`:
//!
//! ```ignore
//! impl ForecastGuest for Supplier {
//!     fn on_forecast_event(e: ForecastEvent) {
//!         if let ForecastEvent::Asked((ask, want)) = e {
//!             // At most 8, the best first; an empty list for none.
//!             let _ = forecasts::answer(ask, &[forecasts::Offer {
//!                 title: "GFS 5 days".into(), about: "0.25°".into(),
//!                 ends_ms, size_bytes,
//!                 job: "fetch".into(),
//!                 args: vec![("days".into(), Value::Int(5))],
//!             }]);
//!         }
//!     }
//! }
//! // `run_job("fetch", args)` must return an `Err` with one line for the
//! // person when it did not get the forecast.
//! ```

wit_bindgen::generate!({
    world: "plugin-timed",
    path: "../dhruva-plugin-api/wit",
    pub_export_macro: true,
    export_macro_name: "export_all_guests",
    default_bindings_module: "dhruva_plugin_sdk",
});

pub use exports::dhruva::plugin::forecast_guest::Guest as ForecastGuest;
pub use exports::dhruva::plugin::guest::Guest;
pub use exports::dhruva::plugin::time_guest::Guest as TimeGuest;

/// Export your plugin (it implements [`Guest`]). It also exports `time-guest`
/// and `forecast-guest` with handlers that do nothing; use one of the other
/// `export_plugin_with_...` macros to act on those events.
#[macro_export]
macro_rules! export_plugin {
    ($ty:ident) => {
        $crate::__no_time_events!($ty);
        $crate::__no_forecast_events!($ty);
        $crate::export_all_guests!($ty);
    };
}

/// [`export_plugin!`] for a plugin that implements [`TimeGuest`].
#[macro_export]
macro_rules! export_plugin_with_time {
    ($ty:ident) => {
        $crate::__no_forecast_events!($ty);
        $crate::export_all_guests!($ty);
    };
}

/// [`export_plugin!`] for a plugin that implements [`ForecastGuest`].
#[macro_export]
macro_rules! export_plugin_with_forecasts {
    ($ty:ident) => {
        $crate::__no_time_events!($ty);
        $crate::export_all_guests!($ty);
    };
}

/// [`export_plugin!`] for a plugin that implements [`TimeGuest`] and
/// [`ForecastGuest`].
#[macro_export]
macro_rules! export_plugin_with_time_and_forecasts {
    ($ty:ident) => {
        $crate::export_all_guests!($ty);
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __no_time_events {
    ($ty:ident) => {
        impl $crate::TimeGuest for $ty {
            fn on_time_event(_e: $crate::dhruva::plugin::time_events::TimeEvent) {}
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __no_forecast_events {
    ($ty:ident) => {
        impl $crate::ForecastGuest for $ty {
            fn on_forecast_event(_e: $crate::dhruva::plugin::forecast_events::ForecastEvent) {}
        }
    };
}

pub mod fields;
pub mod jobs;
pub mod storage;

/// Everything a plugin usually needs.
pub mod prelude {
    pub use crate::ForecastGuest;
    pub use crate::TimeGuest;
    pub use crate::dhruva::plugin::forecast_events::{ForecastEvent, Offered, OffersInfo};
    pub use crate::dhruva::plugin::time_events::TimeEvent;
    pub use crate::dhruva::plugin::types::*;
    pub use crate::dhruva::plugin::{
        chart_query, drafts, fields, files, forecasts, layers, log, nav, net, notices,
        route_drafts, routes, settings, storage, timed_layers, ui,
    };
    pub use crate::exports::dhruva::plugin::guest::Guest;
    pub use crate::jobs;
    pub use crate::storage::StorageFile;
    pub use crate::{Node, empty_offers};
}

/// What a plugin that offers nothing returns from `init`.
pub fn empty_offers() -> dhruva::plugin::types::Offers {
    dhruva::plugin::types::Offers {
        layers: Vec::new(),
        panels: Vec::new(),
        commands: Vec::new(),
        settings_schema: None,
        wants: Vec::new(),
    }
}

/// A panel node as a normal tree, for building panels by hand.
///
/// WIT has no recursive types, so a panel crosses the API as a flat
/// pre-order list ([`dhruva::plugin::types::UiTree`]). [`Node::flatten`] makes
/// that list. It is iterative, so a deep tree cannot overflow the stack here.
/// (Dropping a very deep `Node` can, though: build very deep panels as flat
/// lists.)
pub struct Node {
    pub id: String,
    pub kind: dhruva::plugin::types::UiKind,
    pub children: Vec<Node>,
    /// See [`Node::off`].
    pub off: Option<String>,
    /// See [`Node::hint`].
    pub hints: Vec<(String, String)>,
}

impl Node {
    pub fn new(
        id: impl Into<String>,
        kind: dhruva::plugin::types::UiKind,
        children: Vec<Node>,
    ) -> Self {
        Node {
            id: id.into(),
            kind,
            children,
            off: None,
            hints: Vec::new(),
        }
    }

    /// Greys this node and everything in it out. `reason` says why in a few
    /// words ("Set To first", at most 80 characters); empty shows none.
    pub fn off(mut self, reason: impl Into<String>) -> Self {
        self.off = Some(reason.into());
        self
    }

    /// Greys the node out when there is a reason to, else leaves it as it is.
    pub fn off_if(mut self, reason: Option<impl Into<String>>) -> Self {
        self.off = reason.map(Into::into);
        self
    }

    /// Adds a display hint (at most 8). Looks only: the panel must make
    /// sense when the app ignores it.
    pub fn hint(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.hints.push((name.into(), value.into()));
        self
    }

    /// The tree as a pre-order list with child counts.
    pub fn flatten(self) -> dhruva::plugin::types::UiTree {
        let mut out = Vec::new();
        let mut todo = vec![self];
        while let Some(n) = todo.pop() {
            out.push(dhruva::plugin::types::UiFlatNode {
                id: n.id,
                kind: n.kind,
                child_count: n.children.len() as u32,
                off: n.off,
                hints: n.hints,
            });
            todo.extend(n.children.into_iter().rev());
        }
        out
    }
}
