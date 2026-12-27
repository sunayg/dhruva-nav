// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: raises 1,000 notices in `init`. Nothing else is wrong.

use dhruva_plugin_sdk::prelude::*;

struct NoticeFlood;

impl Guest for NoticeFlood {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        for i in 0..1000 {
            // Ignore the answer: the engine is meant to say "rate limited".
            let _ = notices::raise(&Notice {
                title: format!("Notice {i}"),
                text: "Flood".to_string(),
                level: Level::Info,
                sound: false,
            });
        }
        Ok(empty_offers())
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

dhruva_plugin_sdk::export_plugin!(NoticeFlood);
