// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin for time-based layers. `run-command("go")` publishes the layer
//! `timed` with three features: two with good ranges and one whose range runs
//! backwards (the engine leaves that one out and keeps the others).
//! `run-command("big")` publishes 300,000 timed features, over the limit of
//! 200,000: the host refuses it as it would a plain layer.
//!
//! It asks for chart-time events and exports `time-guest`: each event it gets
//! is logged as `time-event <what>` (for the engine's tests).

use dhruva_plugin_sdk::dhruva::plugin::timed_layers::{TimedFeature, TimedLayerData};
use dhruva_plugin_sdk::prelude::*;

struct TimedLayer;

fn dot(i: u32) -> Feature {
    Feature {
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
    }
}

fn timed(i: u32, from_ms: i64, to_ms: i64) -> TimedFeature {
    TimedFeature {
        feature: dot(i),
        from_ms,
        to_ms,
    }
}

impl Guest for TimedLayer {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let cmd = |name: &str| CommandInfo {
            name: name.to_string(),
            title: name.to_string(),
            effect: EffectClass::Computes,
            is_job: false,
            takes_position: false,
        };
        Ok(Offers {
            layers: vec![LayerInfo {
                id: "timed".to_string(),
                name: "Timed".to_string(),
            }],
            commands: vec![cmd("go"), cmd("big")],
            wants: vec![EventKind::ChartTime],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        let features = match name.as_str() {
            "go" => vec![
                timed(0, 1_000, 2_000),
                timed(1, 2_000, 3_000),
                timed(2, 9_000, 4_000),
            ],
            "big" => (0..300_000u32).map(|i| timed(i, 0, 1_000)).collect(),
            _ => return Err("unknown command".to_string()),
        };
        match timed_layers::set_timed_layer(&TimedLayerData {
            layer: "timed".to_string(),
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

impl TimeGuest for TimedLayer {
    fn on_time_event(e: TimeEvent) {
        let what = match e {
            TimeEvent::ChartTimeChanged(ms) => format!("changed {ms}"),
            TimeEvent::ChartTimeNow => "now".to_string(),
            TimeEvent::FieldDropped(id) => format!("dropped {id}"),
            TimeEvent::FieldReplaced(id) => format!("replaced {id}"),
            TimeEvent::FieldsChanged => "fields changed".to_string(),
        };
        log::log(&LogLine {
            level: LogLevel::Info,
            text: format!("time-event {what}"),
        });
    }
}

dhruva_plugin_sdk::export_plugin_with_time!(TimedLayer);
