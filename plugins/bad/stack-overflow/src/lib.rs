// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: recurses without end in `run-command("go")`. Nothing else
//! is wrong.

use dhruva_plugin_sdk::prelude::*;

struct StackOverflow;

/// Not a tail call: each level keeps a value that is used after it returns.
#[inline(never)]
#[allow(unconditional_recursion)]
fn recurse(depth: u64) -> u64 {
    let pad = [depth as u8; 64];
    let below = recurse(std::hint::black_box(depth) + 1);
    below + u64::from(std::hint::black_box(pad)[0])
}

impl Guest for StackOverflow {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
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
        if name == "go" {
            return Ok(Value::Int(recurse(0) as i64));
        }
        Err("unknown command".to_string())
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(StackOverflow);
