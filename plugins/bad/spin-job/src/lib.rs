// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: loops forever in `run-job` and ignores the cancel flag.
//! Nothing else is wrong. The job is called `spin`.

use dhruva_plugin_sdk::prelude::*;

struct SpinJob;

impl Guest for SpinJob {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        Ok(Offers {
            commands: vec![CommandInfo {
                name: "spin".to_string(),
                title: "Spin".to_string(),
                effect: EffectClass::Computes,
                is_job: true,
                takes_position: false,
            }],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, _node: String, _action: UiAction) {}

    fn run_command(_name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no commands".to_string())
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        loop {
            std::hint::black_box(());
        }
    }
}

dhruva_plugin_sdk::export_plugin!(SpinJob);
