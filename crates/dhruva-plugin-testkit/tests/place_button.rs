// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The place-button sample in the kit: a press on a tapped place.

mod common;

use common::plugin;
use dhruva_plugin_testkit::CallError;
use dhruva_plugin_testkit::protocol::{LatLon, UiKind, UiNode};

fn ll(lat_deg: f64, lon_deg: f64) -> LatLon {
    LatLon { lat_deg, lon_deg }
}

fn said(panel: &UiNode) -> String {
    match &panel.children[0].kind {
        UiKind::Text { text, .. } => text.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_press_on_a_place_opens_the_panel_with_it() {
    let mut kit = plugin("place-button").start().unwrap();
    kit.press_place("show", ll(48.5, -4.25), Some("Old Quay"))
        .unwrap();
    assert_eq!(
        said(&kit.panel("place").unwrap()),
        "Old Quay at 48.5000, -4.2500"
    );
    assert_eq!(kit.opened_panels(), ["place"]);
    kit.press_place("show", ll(-10.0, 179.0), None).unwrap();
    assert_eq!(said(&kit.panel("place").unwrap()), "-10.0000, 179.0000");
    assert_eq!(kit.problems(), Vec::<String>::new());
    assert_eq!(kit.warnings(), Vec::<String>::new());
}

#[test]
fn a_command_that_is_no_place_button_cannot_be_pressed() {
    let mut kit = plugin("place-button").start().unwrap();
    assert_eq!(
        kit.press_place("nothing", ll(0.0, 0.0), None),
        Err(CallError::NoSuchCommand("nothing".into()))
    );
    for (lat, lon) in [(91.0, 0.0), (0.0, f64::NAN)] {
        assert!(kit.press_place("show", ll(lat, lon), None).is_err());
    }
}
