// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: executes `unreachable` in `init`. Nothing else is wrong.

use dhruva_plugin_sdk::prelude::*;

struct TrapInit;

impl Guest for TrapInit {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        #[cfg(target_arch = "wasm32")]
        core::arch::wasm32::unreachable();
        #[cfg(not(target_arch = "wasm32"))]
        std::process::abort();
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(_name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no commands".to_string())
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(TrapInit);
