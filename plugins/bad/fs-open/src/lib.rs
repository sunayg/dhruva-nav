// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin that touches the file system the old way, through `std::fs`:
//! it proves a plugin finds no folder there (its files go through `storage`).
//! `run-command("go")` opens the
//! file named by the `path` argument and reads a few bytes. Returns
//! `error: …` if the open or the read failed, `read N` if it worked.
//! Nothing may open: the host has no folder to give.

use dhruva_plugin_sdk::prelude::*;
use std::io::Read;

struct FsOpen;

impl Guest for FsOpen {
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

    fn run_command(name: String, args: Vec<Arg>) -> Result<Value, String> {
        if name != "go" {
            return Err("unknown command".to_string());
        }
        let path = args
            .iter()
            .find_map(|(n, v)| match v {
                Value::Text(t) if n == "path" => Some(t.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "/x".to_string());
        let mut buf = [0u8; 16];
        let r = std::fs::File::open(&path).and_then(|mut f| f.read(&mut buf));
        Ok(Value::Text(match r {
            Ok(n) => format!("read {n}"),
            Err(e) => format!("error: {e}"),
        }))
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(FsOpen);
