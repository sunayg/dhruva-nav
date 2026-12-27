// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Range rings: the sample plugin for the Dhruva plugin API.
//!
//! Draws circles of 1, 2, 3 ... nautical miles (the step and the count are
//! settings) around a saved mark, as one chart layer. It shows what a
//! plugin can do with the API: settings from a schema, a layer, a panel, a
//! command, and reading routes and marks.

pub mod geometry;

// The plugin itself only builds for the component target. The geometry
// above builds and tests on the host.
#[cfg(target_arch = "wasm32")]
mod plugin;
