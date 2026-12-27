// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: in `init`, grows memory 1 MiB at a time, up to 2 GiB.
//! Nothing else is wrong.

use dhruva_plugin_sdk::prelude::*;

struct MemoryHog;

impl Guest for MemoryHog {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        const MIB: usize = 1024 * 1024;
        let mut hoard: Vec<Vec<u8>> = Vec::new();
        for _ in 0..2048 {
            // Nonzero bytes, so the pages are really used.
            hoard.push(vec![0xA5; MIB]);
        }
        std::hint::black_box(&hoard);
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

dhruva_plugin_sdk::export_plugin!(MemoryHog);
