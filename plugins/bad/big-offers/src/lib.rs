// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: offers 256 commands with 20,000-character titles, about
//! 5 MiB of offers. Nothing else is wrong.

use dhruva_plugin_sdk::prelude::*;

struct BigOffers;

impl Guest for BigOffers {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let title = "t".repeat(20_000);
        let commands = (0..256)
            .map(|i| CommandInfo {
                name: format!("cmd{i}"),
                title: title.clone(),
                effect: EffectClass::Computes,
                is_job: false,
                takes_position: false,
            })
            .collect();
        Ok(Offers {
            commands,
            ..empty_offers()
        })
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

dhruva_plugin_sdk::export_plugin!(BigOffers);
