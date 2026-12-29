// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: each command sets (or updates) a panel with one kind of bad
//! data: a NaN table cell, an off-globe box, a NaN value, a time far outside
//! 1970 to 9999. `good` sets a fine one. A command gives back the host's
//! answer: `Ok` if the panel was taken, `Err(<the error>)` if it was refused.
//! Nothing else is wrong.

use dhruva_plugin_sdk::prelude::*;

struct BadPanelData;

const COMMANDS: [&str; 7] = [
    "nan-cell",
    "off-globe-box",
    "nan-value",
    "far-time",
    "far-chart-time",
    "update-nan",
    "good",
];

fn tree(kind: UiKind) -> UiTree {
    Node::new("n", kind, vec![]).flatten()
}

fn panel_for(name: &str) -> Option<UiTree> {
    let kind = match name {
        "nan-cell" => UiKind::DataTable(UiDataTable {
            columns: vec!["a".to_string(), "b".to_string()],
            rows: vec![vec![
                Cell::Number((f64::NAN, Quantity::Count)),
                Cell::Text("x".to_string()),
            ]],
        }),
        "off-globe-box" => UiKind::Area(UiArea {
            label: "box".to_string(),
            at: Some(GeoBox {
                south_deg: 0.0,
                west_deg: 0.0,
                north_deg: 120.0,
                east_deg: 1.0,
            }),
        }),
        "nan-value" | "update-nan" => UiKind::Value(UiValue {
            label: "v".to_string(),
            number: f64::NAN,
            quantity: Quantity::Count,
        }),
        "far-time" => UiKind::DataTable(UiDataTable {
            columns: vec!["t".to_string()],
            rows: vec![vec![Cell::Time(i64::MAX)]],
        }),
        "far-chart-time" => UiKind::Chart(UiChart {
            kind: ChartKind::Line,
            x: Axis::Time,
            series: vec![Series {
                name: "s".to_string(),
                points: vec![(1e300, 1.0)],
            }],
        }),
        "good" => UiKind::DataTable(UiDataTable {
            columns: vec!["t".to_string()],
            rows: vec![vec![Cell::Time(1_700_000_000_000)]],
        }),
        _ => return None,
    };
    Some(tree(kind))
}

impl Guest for BadPanelData {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            panels: vec![PanelInfo {
                id: "main".to_string(),
                title: "Main".to_string(),
                menu: true,
            }],
            commands: COMMANDS
                .iter()
                .map(|c| CommandInfo {
                    name: (*c).to_string(),
                    title: (*c).to_string(),
                    effect: EffectClass::Computes,
                    is_job: false,
                    takes_position: false,
                })
                .collect(),
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        let Some(t) = panel_for(&name) else {
            return Err("unknown command".to_string());
        };
        let r = if name == "update-nan" {
            ui::update_node("main", &t)
        } else {
            ui::set_panel("main", &t)
        };
        match r {
            Ok(()) => Ok(Value::Bool(true)),
            Err(e) => Err(format!("{e:?}")),
        }
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(BadPanelData);
