// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin that misbehaves on purpose: sleeps 60 s in `on-event`.
//!
//! The sleep is a WASI poll in host code, which the epoch timer cannot
//! interrupt by itself: the host must.

use dhruva_plugin_sdk::prelude::*;

struct SleepQuick;

impl Guest for SleepQuick {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            wants: vec![EventKind::SettingsChanged, EventKind::Fix],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(_name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no commands".to_string())
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(SleepQuick);
