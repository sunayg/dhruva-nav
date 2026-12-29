// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Sample plugin: buttons on the chart, rows to pick from, and a second
//! panel opened from a row. The harbours are made up.
//!
//! - "Harbours" (with a count and an age) opens the list.
//! - A warning button reaches `on_ui` and reads the list again.
//! - A third button shows only away from everything the plugin draws.
//! - The list can be turned round: a pick sends the row's id, so it still
//!   names the same harbour.

use dhruva_plugin_sdk::prelude::*;
use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

const LIST: &str = "list";
const DETAIL: &str = "harbour";
/// Id and name.
const HARBOURS: [(&str, &str); 3] = [
    ("north", "North Quay"),
    ("east", "East Basin"),
    ("south", "South Steps"),
];
/// The list is "old" after this long.
const OLD_AFTER_MS: u64 = 60 * 60 * 1000;

#[derive(Default)]
struct State {
    read_ms: i64,
    reversed: bool,
    picked: Option<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn age(state: &State) -> Cell {
    Cell::Age(Age {
        since_ms: state.read_ms,
        old_after_ms: Some(OLD_AFTER_MS),
    })
}

fn set_buttons(state: &State) -> Result<(), HostError> {
    let button = |id: &str, label: Vec<Cell>| ChartButton {
        id: id.into(),
        label,
        level: Level::Info,
        opens: None,
        outside_only: false,
    };
    let text = |t: &str| Cell::Text(t.into());
    let mut list = button(
        "list",
        vec![text(&format!("{} harbours", HARBOURS.len())), age(state)],
    );
    list.opens = Some(LIST.into());
    let mut again = button("again", vec![text("Read again")]);
    again.level = Level::Warning;
    let mut away = button("away", vec![text("No harbours here")]);
    away.opens = Some(LIST.into());
    away.outside_only = true;
    ui::set_chart_buttons(&[list, again, away])
}

fn button(id: &str, label: &str) -> Node {
    Node::new(
        id,
        UiKind::Button(UiButton {
            label: label.into(),
            style: ButtonStyle::Normal,
        }),
        vec![],
    )
}

fn show_list(state: &State) -> Result<(), HostError> {
    let mut rows: Vec<UiRow> = HARBOURS
        .iter()
        .map(|(id, name)| UiRow {
            id: (*id).into(),
            title: (*name).into(),
            detail: vec![Cell::Text("Made up".into())],
            value: Some(age(state)),
            level: Level::Info,
        })
        .collect();
    if state.reversed {
        rows.reverse();
    }
    let tree = Node::new(
        "root",
        UiKind::Column,
        vec![
            Node::new(
                "rows",
                UiKind::Rows(UiRows {
                    label: "Harbours".into(),
                    rows,
                    selected: state.picked.clone(),
                }),
                vec![],
            ),
            button("reverse", "Turn the list round"),
        ],
    )
    .flatten();
    ui::set_panel(LIST, &tree)
}

fn show_harbour(id: &str) -> Result<(), HostError> {
    let Some((_, name)) = HARBOURS.iter().find(|(i, _)| *i == id) else {
        return Ok(());
    };
    let tree = Node::new(
        "root",
        UiKind::Column,
        vec![
            Node::new(
                "name",
                UiKind::Text(UiText {
                    text: (*name).into(),
                    style: TextStyle::Heading,
                }),
                vec![],
            ),
            button("back", "Back to the list"),
        ],
    )
    .flatten();
    ui::set_panel(DETAIL, &tree)?;
    ui::open_panel(DETAIL)
}

fn report(r: Result<(), HostError>) {
    if let Err(e) = r {
        log::log(&LogLine {
            level: LogLevel::Warn,
            text: format!("the screen was not updated: {e:?}"),
        });
    }
}

struct ChartButtons;

impl Guest for ChartButtons {
    fn init(_ctx: InitContext) -> Result<Offers, String> {
        STATE.with_borrow_mut(|s| {
            s.read_ms = now_ms();
            report(set_buttons(s));
            report(show_list(s));
        });
        let panel = |id: &str, title: &str, menu| PanelInfo {
            id: id.into(),
            title: title.into(),
            menu,
        };
        Ok(Offers {
            panels: vec![
                panel(LIST, "Harbours", true),
                panel(DETAIL, "Harbour", false),
            ],
            ..empty_offers()
        })
    }

    fn on_event(_e: Event) {}

    fn on_ui(panel: String, node: String, action: UiAction) {
        STATE.with_borrow_mut(|s| match (panel.as_str(), node.as_str(), action) {
            ("chart-buttons", "again", _) => {
                s.read_ms = now_ms();
                report(set_buttons(s));
                report(show_list(s));
            }
            (LIST, "reverse", _) => {
                s.reversed = !s.reversed;
                report(show_list(s));
            }
            (LIST, "rows", UiAction::PickRow(id)) => {
                report(show_harbour(&id));
                s.picked = Some(id);
                report(show_list(s));
            }
            (DETAIL, "back", _) => report(ui::open_panel(LIST)),
            _ => {}
        });
    }

    fn run_command(name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown command {name}"))
    }

    fn run_job(_job: u64, name: String, _args: Vec<Arg>) -> Result<Value, String> {
        Err(format!("unknown job {name}"))
    }
}

dhruva_plugin_sdk::export_plugin!(ChartButtons);
