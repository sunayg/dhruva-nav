// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Stub: proposes a stage 6 draft through the unstable `drafts-later`
//! interface (spec §7.5). It only has to build; the host refuses it at load.

wit_bindgen::generate!({
    world: "drafts-later-stub",
    path: "wit",
    features: ["stage6-drafts"],
    generate_all,
});

use dhruva::plugin::drafts_later::{LaterDraft, propose};
use dhruva::plugin::types::*;
use exports::dhruva::plugin::guest::Guest;

struct DraftsLaterStub;

impl Guest for DraftsLaterStub {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        let r = propose(&LaterDraft::ActivateRoute("r1".to_string()), None);
        Err(format!("propose: {r:?}"))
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

export!(DraftsLaterStub);
