// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Guest SDK for writing Dhruva plugins (builds for `wasm32-wasip2`).
//!
//! The bindings are generated from the WIT package `dhruva:plugin@0.1.0`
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
//!                                          FieldDropped(id), FieldReplaced(id) */ }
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

wit_bindgen::generate!({
    world: "plugin-timed",
    path: "../dhruva-plugin-api/wit",
    pub_export_macro: true,
    export_macro_name: "export_plugin_with_time",
    default_bindings_module: "dhruva_plugin_sdk",
});

pub use exports::dhruva::plugin::guest::Guest;
pub use exports::dhruva::plugin::time_guest::Guest as TimeGuest;

/// Export your plugin (it implements [`Guest`]). It also exports `time-guest`
/// with a handler that does nothing; use [`export_plugin_with_time!`] to act
/// on chart-time and field events.
#[macro_export]
macro_rules! export_plugin {
    ($ty:ident) => {
        impl $crate::TimeGuest for $ty {
            fn on_time_event(_e: $crate::dhruva::plugin::time_events::TimeEvent) {}
        }
        $crate::export_plugin_with_time!($ty);
    };
}

pub mod fields;
pub mod storage;

/// Everything a plugin usually needs.
pub mod prelude {
    pub use crate::TimeGuest;
    pub use crate::dhruva::plugin::time_events::TimeEvent;
    pub use crate::dhruva::plugin::types::*;
    pub use crate::dhruva::plugin::{
        chart_query, drafts, fields, files, jobs, layers, log, nav, net, notices, route_drafts,
        routes, settings, storage, timed_layers, ui,
    };
    pub use crate::exports::dhruva::plugin::guest::Guest;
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
        }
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
            });
            todo.extend(n.children.into_iter().rev());
        }
        out
    }
}
