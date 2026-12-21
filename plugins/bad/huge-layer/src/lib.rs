// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: `run-command("go")` publishes a layer of 300,000
//! features (over the limit of 200,000). Nothing else is wrong.

use dhruva_plugin_sdk::prelude::*;

struct HugeLayer;

impl Guest for HugeLayer {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            layers: vec![LayerInfo {
                id: "huge".to_string(),
                name: "Huge".to_string(),
            }],
            commands: vec![CommandInfo {
                name: "go".to_string(),
                title: "Go".to_string(),
                effect: EffectClass::Computes,
                is_job: false,
                takes_position: false,
            }],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        if name != "go" {
            return Err("unknown command".to_string());
        }
        let features = (0..300_000u32)
            .map(|i| Feature {
                id: None,
                details: None,
                role: ColourRole::Primary,
                geometry: Geometry::Point(PointGeometry {
                    at: LatLon {
                        lat_deg: f64::from(i % 1000) * 0.001,
                        lon_deg: f64::from(i / 1000) * 0.001,
                    },
                    symbol: Symbol::Plugin(PluginSymbol::Dot),
                    rotation_deg: 0.0,
                    label: None,
                }),
            })
            .collect();
        match layers::set_layer(&LayerData {
            layer: "huge".to_string(),
            features,
        }) {
            Ok(()) => Ok(Value::Bool(true)),
            Err(e) => Err(format!("{e:?}")),
        }
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(HugeLayer);
