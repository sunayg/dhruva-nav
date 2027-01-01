// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: exports `guest` with other types than the host's. See
//! `wit/world.wit`.

wit_bindgen::generate!({
    world: "old-shape",
    path: "wit",
});

use exports::dhruva::plugin::guest::Guest;

struct OldShape;

impl Guest for OldShape {
    fn init() -> u32 {
        0
    }
    fn on_event() {}
    fn on_ui() {}
    fn run_command() {}
    fn run_job() {}
}

export!(OldShape);
