// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: wants the `forecast-asked` event kind but exports only
//! `guest`, not `forecast-guest`. The host refuses it at load with a plain
//! reason. With the setting `no-wants` it asks for nothing and loads, and its
//! command `ask` shows what asking without the export gets.

wit_bindgen::generate!({
    world: "forecast-no-export",
    path: "wit",
    generate_all,
});

use dhruva::plugin::fields::{Bbox, FieldQuantity};
use dhruva::plugin::forecasts;
use dhruva::plugin::types::*;
use exports::dhruva::plugin::guest::Guest;

struct NoExport;

impl Guest for NoExport {
    fn init(ctx: InitContext) -> Result<Offers, String> {
        let wants = if ctx.settings_json.contains("no-wants") {
            Vec::new()
        } else {
            vec![EventKind::ForecastAsked]
        };
        Ok(Offers {
            layers: Vec::new(),
            panels: Vec::new(),
            commands: vec![CommandInfo {
                name: "ask".to_string(),
                title: "ask".to_string(),
                effect: EffectClass::Reads,
                is_job: false,
                takes_position: false,
            }],
            settings_schema: None,
            wants,
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(_name: String, _args: Vec<Arg>) -> Result<Value, String> {
        let want = forecasts::Want {
            area: Bbox {
                south_deg: 0.0,
                west_deg: 0.0,
                north_deg: 1.0,
                east_deg: 1.0,
            },
            from_ms: 0,
            to_ms: 1,
            quantities: vec![FieldQuantity::WindMps],
        };
        Ok(Value::Text(format!("{:?}", forecasts::ask(&want))))
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

export!(NoExport);
