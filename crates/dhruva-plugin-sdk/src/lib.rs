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
//! # Tools for AI apps (not stable yet)
//!
//! A plugin may also offer tools to AI apps: implement [`AssistantGuest`] and
//! add [`export_assistant!`] beside [`export_plugin!`] or
//! [`export_plugin_with_time!`]:
//!
//! ```ignore
//! dhruva_plugin_sdk::export_plugin!(MyPlugin);
//! dhruva_plugin_sdk::export_assistant!(MyPlugin);
//! ```

wit_bindgen::generate!({
    world: "plugin-timed",
    path: "../dhruva-plugin-api/wit",
    pub_export_macro: true,
    export_macro_name: "export_plugin_with_time",
    default_bindings_module: "dhruva_plugin_sdk",
});

pub use exports::dhruva::plugin::guest::Guest;
pub use exports::dhruva::plugin::time_guest::Guest as TimeGuest;

/// The bindings of the optional, unstable export `assistant-guest`.
pub mod assistant {
    wit_bindgen::generate!({
        world: "assistant-only",
        path: "../dhruva-plugin-api/wit",
        features: ["assistant"],
        pub_export_macro: true,
        export_macro_name: "export_assistant",
        default_bindings_module: "dhruva_plugin_sdk::assistant",
    });
}

pub use assistant::export_assistant;
pub use assistant::exports::dhruva::plugin::assistant_guest::{
    Guest as AssistantGuest, Tool as AssistTool,
};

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
    pub use crate::{AssistTool, AssistantGuest};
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
