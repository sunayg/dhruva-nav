// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: its list of tools for AI apps breaks a rule. The setting
//! `case` picks which: `many` (17 tools), `twice` (one name twice),
//! `schema` (a schema that is no object) or `trap` (`tools` crashes).
//! Everything else is fine.

use dhruva_plugin_sdk::prelude::*;

struct AssistBad;

impl Guest for AssistBad {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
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

fn tool(name: &str, schema: &str) -> AssistTool {
    AssistTool {
        name: name.to_string(),
        description: "A tool.".to_string(),
        input_schema: schema.to_string(),
        is_job: false,
        uses_network: false,
    }
}

impl AssistantGuest for AssistBad {
    fn tools() -> Vec<AssistTool> {
        let case = settings::get();
        assert!(!case.contains("trap"), "tools() crashes");
        if case.contains("many") {
            (0..17)
                .map(|i| tool(&format!("t{i}"), r#"{"type":"object"}"#))
                .collect()
        } else if case.contains("twice") {
            vec![tool("t0", "{}"), tool("t0", "{}")]
        } else {
            vec![tool("t0", "[]")]
        }
    }

    fn ask_person(_name: String, _args: String) -> Result<String, String> {
        Ok("nothing".to_string())
    }

    fn run_tool(_job: u64, _name: String, _args: String) -> Result<String, String> {
        Ok("{}".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(AssistBad);
dhruva_plugin_sdk::export_assistant!(AssistBad);
