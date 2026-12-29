// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Sample plugin: a button on a tapped place. "Show this place" is in the
//! sheet of a tap on the chart; the press opens a panel that says where.
//!
//! A command with `takes_position` that is not a job is such a button, named
//! by its title. The press arrives as `on_ui("chart-place", <command>,
//! UiAction::SetPosition)`.

use dhruva_plugin_sdk::prelude::*;

const PANEL: &str = "place";
/// The command, and the node its press comes with.
const SHOW: &str = "show";

fn show(place: Option<&PickedPlace>) -> Result<(), HostError> {
    let text = match place {
        None => "Tap the chart, then \"Show this place\".".to_string(),
        Some(p) => {
            let at = format!("{:.4}, {:.4}", p.at.lat_deg, p.at.lon_deg);
            match &p.name {
                Some(name) => format!("{name} at {at}"),
                None => at,
            }
        }
    };
    let tree = Node::new(
        "root",
        UiKind::Column,
        vec![Node::new(
            "where",
            UiKind::Text(UiText {
                text,
                style: TextStyle::Body,
            }),
            vec![],
        )],
    )
    .flatten();
    ui::set_panel(PANEL, &tree)
}

fn report(r: Result<(), HostError>) {
    if let Err(e) = r {
        log::log(&LogLine {
            level: LogLevel::Warn,
            text: format!("the screen was not updated: {e:?}"),
        });
    }
}

struct PlaceButton;

impl Guest for PlaceButton {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        report(show(None));
        Ok(Offers {
            commands: vec![CommandInfo {
                name: SHOW.into(),
                title: "Show this place".into(),
                effect: EffectClass::Reads,
                is_job: false,
                takes_position: true,
            }],
            panels: vec![PanelInfo {
                id: PANEL.into(),
                title: "Places".into(),
                menu: true,
            }],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(panel: String, node: String, action: UiAction) {
        if let ("chart-place", SHOW, UiAction::SetPosition(place)) =
            (panel.as_str(), node.as_str(), action)
        {
            report(show(Some(&place)));
            report(ui::open_panel(PANEL));
        }
    }

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown command {name}"))
    }

    fn run_job(_job: u64, name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown job {name}"))
    }
}

dhruva_plugin_sdk::export_plugin!(PlaceButton);
