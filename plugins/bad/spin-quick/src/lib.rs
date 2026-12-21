// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: loops forever in `on-event`. Nothing else is wrong.

use dhruva_plugin_sdk::prelude::*;

struct SpinQuick;

impl Guest for SpinQuick {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            wants: vec![EventKind::SettingsChanged, EventKind::Fix],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {
        loop {
            std::hint::black_box(());
        }
    }

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(_name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no commands".to_string())
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(SpinQuick);
