// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: wants the `chart-time` event kind but exports only `guest`,
//! not `time-guest`. The host refuses it at load with a plain reason. (With
//! the setting `no-wants` it asks for nothing and loads.)

wit_bindgen::generate!({
    world: "chart-time-no-export",
    path: "wit",
    generate_all,
});

use dhruva::plugin::types::*;
use exports::dhruva::plugin::guest::Guest;

struct NoExport;

impl Guest for NoExport {
    fn init(ctx: InitContext) -> Result<Offers, String> {
        // Settings that say "no-wants" make it a plugin that loads fine but
        // has no `time-guest` (for the test kit's error for such a guest).
        let wants = if ctx.settings_json.contains("no-wants") {
            Vec::new()
        } else {
            vec![EventKind::ChartTime]
        };
        Ok(Offers {
            layers: Vec::new(),
            panels: Vec::new(),
            commands: Vec::new(),
            settings_schema: None,
            wants,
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

export!(NoExport);
