// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Greyed-out nodes, display hints, picked places and `fields-changed` on
//! the wire (panel gaps design, 2026-12-28).

use dhruva_plugin_protocol::*;
use std::io::Cursor;

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
    m: &T,
) -> Result<T, FrameError> {
    let mut buf = Vec::new();
    write_frame(&mut buf, m).unwrap();
    read_frame(&mut Cursor::new(buf))
}

fn button() -> UiNode {
    let kind = UiKind::Button {
        label: "Compute".into(),
        style: ButtonStyle::Primary,
    };
    UiNode::new("go", kind, vec![])
}

fn place(name: Option<String>) -> UiAction {
    UiAction::SetPosition(PickedPlace {
        at: LatLon {
            lat_deg: 50.0,
            lon_deg: -1.0,
        },
        name,
    })
}

#[test]
fn ui_node_with_off_and_hints_round_trips() {
    let inner = button().with_off("Set To first").with_hint("folded", "yes");
    assert_eq!(inner.off.as_deref(), Some("Set To first"));
    let tree = UiNode::new("root", UiKind::Column, vec![inner, button_named("b")]);
    let back = round_trip(&tree).unwrap();
    assert_eq!(back, tree);
    assert_eq!(back.children[0].hints, [("folded".into(), "yes".into())]);
    assert_eq!(back.children[1].off, None);
    assert!(back.children[1].hints.is_empty());
}

fn button_named(id: &str) -> UiNode {
    let mut b = button();
    b.id = id.into();
    b
}

#[test]
fn off_over_80_chars_is_refused() {
    assert!(round_trip(&button().with_off("é".repeat(80))).is_ok());
    assert!(round_trip(&button().with_off("é".repeat(81))).is_err());
}

#[test]
fn ninth_hint_is_refused() {
    let with = |n: usize| (0..n).fold(button(), |b, i| b.with_hint(format!("h{i}"), "v"));
    assert!(round_trip(&with(8)).is_ok());
    assert!(round_trip(&with(9)).is_err());
}

#[test]
fn long_hint_name_or_value_is_refused() {
    assert!(round_trip(&button().with_hint("n".repeat(32), "v".repeat(64))).is_ok());
    assert!(round_trip(&button().with_hint("n".repeat(33), "v")).is_err());
    assert!(round_trip(&button().with_hint("n", "v".repeat(65))).is_err());
}

#[test]
fn picked_place_round_trips() {
    for name in [None, Some("Harbour Bay".to_string())] {
        let a = place(name);
        assert_eq!(round_trip(&a).unwrap(), a);
    }
    assert!(round_trip(&place(Some("x".repeat(201)))).is_err());
    let named = |n: usize| UiKind::Position {
        label: "To".into(),
        at: None,
        name: Some("x".repeat(n)),
    };
    assert!(round_trip(&named(200)).is_ok());
    assert!(round_trip(&named(201)).is_err());
}

#[test]
fn fields_changed_round_trips() {
    let e = TimeEvent::FieldsChanged;
    assert_eq!(round_trip(&e).unwrap(), e);
}
