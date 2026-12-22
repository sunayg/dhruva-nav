// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin that misbehaves on purpose: tries a TCP connection (to the
//! `addr` argument) in `run-command("go")`. The host must refuse it. Returns the error text, or
//! `connected` if (wrongly) it worked.

use dhruva_plugin_sdk::prelude::*;

struct TcpConnect;

impl Guest for TcpConnect {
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
        // The test passes the address of a listener that is really there, so
        // only the host's refusal can stop the connection.
        let addr = args
            .iter()
            .find_map(|(n, v)| match v {
                Value::Text(t) if n == "addr" => Some(t.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "127.0.0.1:9".to_string());
        match std::net::TcpStream::connect(addr.as_str()) {
            Ok(_) => Ok(Value::Text("connected".to_string())),
            Err(e) => Ok(Value::Text(format!("refused: {e}"))),
        }
    }

    fn run_job(_job: u64, _name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err("no jobs".to_string())
    }
}

dhruva_plugin_sdk::export_plugin!(TcpConnect);
