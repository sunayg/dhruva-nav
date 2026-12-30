// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The chart-button sample in the kit: what it puts on the chart, and what a
//! pick and a press do.

mod common;

use common::*;
use dhruva_plugin_testkit::protocol::{Level, UiAction, UiKind, UiNode, Value};

fn rows(panel: &UiNode) -> Vec<String> {
    let found = panel.children.iter().find(|c| c.id == "rows");
    match &found.expect("a rows node").kind {
        UiKind::Rows { rows, .. } => rows.iter().map(|r| r.id.clone()).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_sample_shows_buttons_and_rows() {
    let mut kit = plugin("chart-buttons").start().unwrap();
    let buttons = kit.chart_buttons();
    let ids: Vec<&str> = buttons.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["list", "again", "away"]);
    assert_eq!(buttons[0].opens.as_deref(), Some("list"));
    assert_eq!(buttons[1].level, Level::Warning);
    assert!(buttons[2].outside_only);
    let menu: Vec<bool> = kit.offers().panels.iter().map(|p| p.menu).collect();
    assert_eq!(menu, [true, false]);

    assert_eq!(
        rows(&kit.panel("list").unwrap()),
        ["north", "east", "south"]
    );
    kit.ui("list", "reverse", UiAction::Press).unwrap();
    assert_eq!(
        rows(&kit.panel("list").unwrap()),
        ["south", "east", "north"]
    );
    assert_eq!(kit.opened_panels(), Vec::<String>::new());
    kit.ui("list", "rows", UiAction::PickRow("east".into()))
        .unwrap();
    assert!(kit.panel("harbour").is_some());
    assert_eq!(kit.opened_panels(), ["harbour"]);
    kit.ui("chart-buttons", "again", UiAction::Press).unwrap();
    assert_eq!(kit.problems(), Vec::<String>::new());
}

#[test]
fn a_waiting_job_answers_a_press() {
    let mut kit = plugin("chart-buttons").start().unwrap();
    kit.press_during_job("list", "reverse", UiAction::Press);
    kit.cancel_after_presses(3);
    let done = kit.job(3, "wait", &[]).unwrap();
    assert_eq!(done, Value::Text("stopped".into()));
    assert_eq!(
        rows(&kit.panel("list").unwrap()),
        ["south", "east", "north"]
    );
    assert_eq!(kit.problems(), Vec::<String>::new());
}
