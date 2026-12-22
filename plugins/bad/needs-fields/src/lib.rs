// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin: built against a world that also imports the `@unstable`
//! `fields` interface (spec §7.5, stage 5), which the stage 4 host does not
//! provide. It does not use the SDK, because the SDK's world has no such
//! import. `init` calls `fields.list-fields` so the import is really there.

wit_bindgen::generate!({
    world: "needs-fields",
    path: "wit",
    features: ["fields"],
    generate_all,
});

use dhruva::plugin::types::*;
use exports::dhruva::plugin::guest::Guest;

struct NeedsFields;

impl Guest for NeedsFields {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let n = dhruva::plugin::fields::list_fields().map(|v| v.len());
        Err(format!("fields answered: {n:?}"))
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

export!(NeedsFields);
