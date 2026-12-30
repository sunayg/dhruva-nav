// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: `run-command("go")` sets a panel 10,000 levels deep.
//! Nothing else is wrong. The list is built flat, so the plugin itself does
//! not recurse.

use dhruva_plugin_sdk::prelude::*;

struct DeepPanel;

impl Guest for DeepPanel {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            panels: vec![PanelInfo {
                id: "deep".to_string(),
                title: "Deep".to_string(),
                menu: true,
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
        const DEPTH: u32 = 10_000;
        // A chain: each column holds the next one; the last one is a divider.
        let tree: UiTree = (0..DEPTH)
            .map(|i| UiFlatNode {
                id: format!("n{i}"),
                kind: if i + 1 == DEPTH {
                    UiKind::Divider
                } else {
                    UiKind::Column
                },
                child_count: u32::from(i + 1 != DEPTH),
                off: None,
                hints: Vec::new(),
            })
            .collect();
        match ui::set_panel("deep", &tree) {
            Ok(()) => Ok(Value::Bool(true)),
            Err(e) => Err(format!("{e:?}")),
        }
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(DeepPanel);
