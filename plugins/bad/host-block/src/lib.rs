// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: `run-command("go")` and the job `work` each make one host
//! call (a log line) and return. The host's tests use a hook that makes that
//! one host call block forever, to be sure no call can hold a worker for good.

use dhruva_plugin_sdk::prelude::*;

struct HostBlock;

fn one_host_call() {
    log::log(&LogLine {
        level: LogLevel::Info,
        text: "one host call".to_string(),
    });
}

impl Guest for HostBlock {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            commands: vec![
                CommandInfo {
                    name: "go".to_string(),
                    title: "Go".to_string(),
                    effect: EffectClass::Computes,
                    is_job: false,
                    takes_position: false,
                },
                CommandInfo {
                    name: "work".to_string(),
                    title: "Work".to_string(),
                    effect: EffectClass::Computes,
                    is_job: true,
                    takes_position: false,
                },
            ],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        if name != "go" {
            return Err("unknown command".to_string());
        }
        one_host_call();
        Ok(Value::Text("done".to_string()))
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        one_host_call();
        Ok(Value::Text("done".to_string()))
    }
}

dhruva_plugin_sdk::export_plugin!(HostBlock);
