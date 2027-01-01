// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Test plugin for `forecasts`. It is both sides: install it twice under two
//! ids and one asks while the other supplies (for the engine's and the test
//! kit's tests). Everything that happens is logged as `forecast ...`.
//!
//! As a supplier (unless its settings say `no-supply`) it offers three things
//! for any ask: a job that works (`ok`), one that fails (`fail`) and one that
//! runs until it is cancelled (`wait`).
//!
//! As an asker it asks from the panel (`ask`, `get-0` to `get-2`, `cancel`),
//! and from the commands `ask` and `get`, which answer with what the host
//! said.

use std::cell::{Cell, RefCell};

use dhruva_plugin_sdk::dhruva::plugin::fields::{Bbox, FieldQuantity};
use dhruva_plugin_sdk::prelude::*;

struct ForecastProbe;

thread_local! {
    /// The live ask and the ids of the offers it got.
    static ASK: Cell<u64> = const { Cell::new(0) };
    static OFFERS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn say(text: String) {
    log::log(&LogLine {
        level: LogLevel::Info,
        text: format!("forecast {text}"),
    });
}

fn outcome<T: std::fmt::Debug>(r: Result<T, HostError>) -> String {
    match r {
        Ok(v) => format!("ok {v:?}"),
        Err(e) => format!("err {e:?}"),
    }
}

fn want() -> forecasts::Want {
    forecasts::Want {
        area: Bbox {
            south_deg: 40.0,
            west_deg: 170.0,
            north_deg: 45.0,
            east_deg: -170.0,
        },
        from_ms: 1_000_000,
        to_ms: 90_000_000,
        quantities: vec![FieldQuantity::WindMps, FieldQuantity::WaveHeightM],
    }
}

fn ask() -> String {
    let r = forecasts::ask(&want());
    if let Ok(n) = r {
        ASK.set(n);
        OFFERS.with_borrow_mut(Vec::clear);
    }
    outcome(r)
}

fn get(i: usize) -> String {
    let id = OFFERS
        .with_borrow(|o| o.get(i).cloned())
        .unwrap_or_default();
    outcome(forecasts::get(ASK.get(), &id))
}

fn offer(mode: &str) -> forecasts::Offer {
    forecasts::Offer {
        title: format!("Probe {mode}"),
        about: "A made-up forecast".to_string(),
        ends_ms: 100_000_000,
        size_bytes: 100_000,
        job: "fetch".to_string(),
        args: vec![("mode".to_string(), Value::Text(mode.to_string()))],
    }
}

fn button(id: &str) -> Node {
    Node::new(
        id,
        UiKind::Button(UiButton {
            label: id.to_string(),
            style: ButtonStyle::Normal,
        }),
        vec![],
    )
}

impl Guest for ForecastProbe {
    fn init(ctx: InitContext) -> Result<Offers, String> {
        let buttons = ["ask", "get-0", "get-1", "get-2", "cancel"].map(button);
        let tree = Node::new("root", UiKind::Column, buttons.into()).flatten();
        ui::set_panel("main", &tree).map_err(|e| format!("{e:?}"))?;
        let command = |name: &str, is_job: bool| CommandInfo {
            name: name.to_string(),
            title: name.to_string(),
            effect: EffectClass::Network,
            is_job,
            takes_position: false,
        };
        let wants = if ctx.settings_json.contains("no-supply") {
            vec![]
        } else {
            vec![EventKind::ForecastAsked]
        };
        Ok(Offers {
            panels: vec![PanelInfo {
                id: "main".to_string(),
                title: "Probe".to_string(),
                menu: true,
            }],
            commands: vec![
                command("fetch", true),
                command("ask", false),
                command("get", false),
            ],
            wants,
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(_panel: String, node: String, _action: UiAction) {
        let said = match node.as_str() {
            "ask" => ask(),
            "cancel" => outcome(forecasts::cancel(ASK.get())),
            other => match other.strip_prefix("get-").and_then(|i| i.parse().ok()) {
                Some(i) => get(i),
                None => return,
            },
        };
        say(format!("{node} {said}"));
    }

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        match name.as_str() {
            "ask" => Ok(Value::Text(ask())),
            "get" => Ok(Value::Text(get(0))),
            _ => Err("no such command".to_string()),
        }
    }

    fn run_job(job: u64, _name: String, args: Vec<Arg>) -> Result<Value, String> {
        let mode = match args.first() {
            Some((_, Value::Text(t))) => t.clone(),
            _ => return Err("no mode".to_string()),
        };
        let _ = jobs::progress(job, Some(0.5), "half");
        match mode.as_str() {
            "ok" => Ok(Value::Text("done".to_string())),
            "fail" => Err("No data\nfor that".to_string()),
            _ => {
                while !jobs::is_cancelled(job) {
                    let _ = jobs::wait(job, 100);
                }
                Err("cancelled".to_string())
            }
        }
    }
}

impl ForecastGuest for ForecastProbe {
    fn on_forecast_event(e: ForecastEvent) {
        match e {
            ForecastEvent::Asked((ask, w)) => {
                say(format!(
                    "asked {ask} {} {} {} {} {} {} {:?}",
                    w.area.south_deg,
                    w.area.west_deg,
                    w.area.north_deg,
                    w.area.east_deg,
                    w.from_ms,
                    w.to_ms,
                    w.quantities
                ));
                let offers = ["ok", "fail", "wait"].map(offer);
                say(format!(
                    "answered {}",
                    outcome(forecasts::answer(ask, &offers))
                ));
            }
            ForecastEvent::Offers(info) => {
                let list: Vec<String> = info
                    .offers
                    .iter()
                    .map(|o| {
                        format!(
                            "[{}|{}|{}|{}]",
                            o.title, o.supplier, o.ends_ms, o.size_bytes
                        )
                    })
                    .collect();
                say(format!(
                    "offers {} metered={} unanswered={} {}",
                    info.ask,
                    info.metered,
                    info.unanswered,
                    list.concat()
                ));
                ASK.set(info.ask);
                OFFERS.set(info.offers.into_iter().map(|o| o.id).collect());
            }
            ForecastEvent::Progress((fraction, text)) => {
                say(format!("progress {fraction:?} {text}"));
            }
            ForecastEvent::Done => say("done".to_string()),
            ForecastEvent::Stopped => say("stopped".to_string()),
            ForecastEvent::Failed(why) => say(format!("failed {why}")),
        }
    }
}

dhruva_plugin_sdk::export_plugin_with_forecasts!(ForecastProbe);
