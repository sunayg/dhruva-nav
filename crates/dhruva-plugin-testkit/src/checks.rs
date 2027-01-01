// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Checks on what a plugin published: layers, panels, notices and drafts.
//!
//! The host and the engine already refuse what breaks a hard limit (too many
//! features, a NaN point, a tree that is too deep). These checks find what
//! they let through but a person would call a bug: two features with one id,
//! a polygon of two points, two panel nodes with one id, an empty notice, a
//! draft route with one point. Each returns a list of plain sentences; an
//! empty list is a pass.

use dhruva_plugin_protocol::{
    ButtonStyle, Cell, ChartButton, HostError, MAX_BUTTON_CHARS, MAX_CHART_BUTTONS, UiKind,
};
use dhruva_plugin_protocol::{
    DraftProposal, Geometry, LayerData, MAX_PANEL_DEPTH, MAX_PANEL_NODES, Notice, ProposedData,
    UiNode,
};
use std::collections::HashSet;

fn in_range(lat: f64, lon: f64) -> bool {
    lat.is_finite()
        && lon.is_finite()
        && (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
}

/// A layer: positions on Earth, ids that are unique, lines and polygons with
/// enough points and a width.
pub fn check_layer(l: &LayerData) -> Vec<String> {
    let mut out = Vec::new();
    let mut ids = HashSet::new();
    // A time-based layer: the engine leaves out a feature whose range is
    // backwards or outside 1970 to 9999.
    for (i, t) in l.times.iter().enumerate() {
        if let Err(e) = dhruva_plugin_protocol::check_time_range(t) {
            out.push(format!("layer {:?} feature {i}: {e}", l.layer));
        }
    }
    for (i, f) in l.features.iter().enumerate() {
        let name = || match &f.id {
            Some(id) => format!("layer {:?} feature {i} ({id})", l.layer),
            None => format!("layer {:?} feature {i}", l.layer),
        };
        if let Some(id) = &f.id
            && !ids.insert(id.clone())
        {
            out.push(format!(
                "{}: the id is used by another feature of the layer",
                name()
            ));
        }
        let (points, min, width): (Vec<(f64, f64)>, usize, Option<f32>) = match &f.geometry {
            Geometry::Point {
                at, rotation_deg, ..
            } => {
                if !rotation_deg.is_finite() {
                    out.push(format!("{}: the rotation is not a number", name()));
                }
                (vec![(at.lat_deg, at.lon_deg)], 1, None)
            }
            Geometry::Text { at, text } => {
                if text.is_empty() {
                    out.push(format!("{}: the text is empty", name()));
                }
                (vec![(at.lat_deg, at.lon_deg)], 1, None)
            }
            Geometry::Polyline {
                points, width_mm, ..
            } => (
                points.iter().map(|p| (p.lat_deg, p.lon_deg)).collect(),
                2,
                Some(*width_mm),
            ),
            Geometry::Polygon {
                points, width_mm, ..
            } => (
                points.iter().map(|p| (p.lat_deg, p.lon_deg)).collect(),
                3,
                Some(*width_mm),
            ),
        };
        if points.len() < min {
            out.push(format!(
                "{}: needs at least {min} points, has {}",
                name(),
                points.len()
            ));
        }
        if points.iter().any(|&(la, lo)| !in_range(la, lo)) {
            out.push(format!("{}: a position is not on Earth", name()));
        }
        if let Some(w) = width
            && (!w.is_finite() || w <= 0.0)
        {
            out.push(format!("{}: the line width must be above 0", name()));
        }
    }
    out
}

/// A panel: node ids that are unique, and within the bounds of the engine.
pub fn check_panel(panel: &str, root: &UiNode) -> Vec<String> {
    let mut out = Vec::new();
    let mut ids = HashSet::new();
    let mut count = 0usize;
    let mut todo = vec![(root, 1usize)];
    while let Some((n, depth)) = todo.pop() {
        count += 1;
        if !ids.insert(n.id.clone()) {
            out.push(format!("panel {panel:?}: node id {:?} is used twice", n.id));
        }
        if depth > MAX_PANEL_DEPTH {
            out.push(format!(
                "panel {panel:?}: deeper than {MAX_PANEL_DEPTH} levels"
            ));
            break;
        }
        for c in &n.children {
            todo.push((c, depth + 1));
        }
    }
    if count > MAX_PANEL_NODES {
        out.push(format!(
            "panel {panel:?}: {count} nodes, at most {MAX_PANEL_NODES}"
        ));
    }
    out
}

/// The buttons of `ui.set-chart-buttons`, within the engine's limits.
pub fn check_chart_buttons(buttons: &[ChartButton]) -> Result<(), HostError> {
    let chars = |b: &ChartButton| -> usize {
        b.label
            .iter()
            .filter_map(|c| match c {
                Cell::Text(t) => Some(t.chars().count()),
                _ => None,
            })
            .sum()
    };
    if buttons.len() > MAX_CHART_BUTTONS || buttons.iter().any(|b| chars(b) > MAX_BUTTON_CHARS) {
        return Err(HostError::TooLarge);
    }
    Ok(())
}

/// Hints the app does not know. Not a mistake (the app ignores them), but
/// often a misspelt one. It knows:
/// - on any node: `pin` = `bottom`;
/// - on an area: `area` = `view`;
/// - on a button: `nav` = `back` and `look` = `done`;
/// - on a normal button: `look` = `quiet`;
/// - on rows: `opens` = `more`, `look` = `big` or `facts`, `columns` = `1` to `3`,
///   `heads` (only with `columns`) and `chart` = a layer's id;
/// - on rows with `look` = `big` or `board`: `fit` = a layer's id;
/// - on a position: `chart` = a layer's id;
/// - on a position or a date and time: `look` = `row`;
/// - on a date and time: `look` = `time` or `when`; with `look` = `when`,
///   `now` = `yes` or `no` and `until` = UTC milliseconds; with `now`,
///   `first` = `HH:MM`;
/// - on a choice: `look` = `chips`;
/// - on a panel's root only: `on-chart` = `while-open`, `fields` = `mine`,
///   `time-at` = a layer's id, and `time-from` with `time-to` = UTC
///   milliseconds from 1970 to 9999, the second after the first.
pub fn unknown_hints(panel: &str, root: &UiNode) -> Vec<String> {
    unknown_hints_in(panel, root, true)
}

/// [`unknown_hints`] for a node that may not be the panel's root (one sent
/// with `update-node`).
pub(crate) fn unknown_hints_in(panel: &str, root: &UiNode, is_root: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo = vec![root];
    while let Some(n) = todo.pop() {
        for (name, value) in &n.hints {
            let at_root = is_root && std::ptr::eq(n, root);
            if !(known_hint(n, name, value) || at_root && known_root_hint(n, name, value)) {
                out.push(format!(
                    "panel {panel:?}: hint {name:?} on node {:?} is not known",
                    n.id
                ));
            }
        }
        todo.extend(n.children.iter().rev());
    }
    out
}

/// The hints that say something about the whole panel or plugin.
fn known_root_hint(n: &UiNode, name: &str, value: &str) -> bool {
    match (name, value) {
        ("on-chart", "while-open") | ("fields", "mine") => true,
        ("time-at", layer) => !layer.is_empty(),
        // One is nothing without the other.
        ("time-from" | "time-to", _) => is_time_span(n),
        _ => false,
    }
}

/// `time-from` and `time-to` are both there and in order.
fn is_time_span(n: &UiNode) -> bool {
    /// The last millisecond of the year 9999.
    const LAST_MS: i64 = 253_402_300_799_999;
    let ms = |name: &str| {
        let (_, value) = n.hints.iter().find(|(k, _)| k == name)?;
        value
            .parse::<i64>()
            .ok()
            .filter(|v| (0..=LAST_MS).contains(v))
    };
    matches!((ms("time-from"), ms("time-to")), (Some(a), Some(b)) if a < b)
}

fn known_hint(n: &UiNode, name: &str, value: &str) -> bool {
    let rows = matches!(n.kind, UiKind::Rows { .. });
    // A hint that goes with another: that one is there, and known too.
    let with = |name: &str| {
        n.hints
            .iter()
            .any(|(k, v)| k == name && known_hint(n, k, v))
    };
    let when = || {
        n.hints.iter().any(|(k, v)| k == "look" && v == "when")
            && matches!(n.kind, UiKind::DateTime { .. })
    };
    match (name, value) {
        ("area", "view") => matches!(n.kind, UiKind::Area { .. }),
        ("pin", "bottom") => true,
        ("nav", "back") | ("look", "done") | ("closes", "job") => {
            matches!(n.kind, UiKind::Button { .. })
        }
        ("nav", "more") => matches!(n.kind, UiKind::Button { .. } | UiKind::Toggle { .. }),
        ("look", "facts" | "field") => rows,
        // Figures to compare, so in columns.
        ("look", "board") => rows && n.hints.iter().any(|(k, _)| k == "columns"),
        ("look", "add") => matches!(n.kind, UiKind::Position { .. }),
        // Only a button that says Save is honoured (writing-a-plugin.md).
        ("saves", "route") => matches!(
            &n.kind,
            UiKind::Button { label, .. } if label == "Save" || label.starts_with("Save ")
        ),
        ("look", "quiet") => matches!(
            n.kind,
            UiKind::Button {
                style: ButtonStyle::Normal,
                ..
            }
        ),
        ("opens", "more") | ("look", "big") | ("columns", "1" | "2" | "3") => rows,
        // Headings need columns to stand over.
        ("heads", words) => rows && !words.is_empty() && with("columns"),
        ("words", words) => {
            rows && !words.is_empty() && n.hints.iter().any(|(k, v)| k == "look" && v == "board")
        }
        ("chart", layer) => {
            (rows || matches!(n.kind, UiKind::Position { .. })) && !layer.is_empty()
        }
        ("fit", layer) => {
            // Figures, big or in columns.
            rows && !layer.is_empty()
                && n.hints.iter().any(|(k, v)| {
                    k == "look" && (v == "big" || v == "board" && known_hint(n, k, v))
                })
        }
        ("look", "row") => matches!(n.kind, UiKind::Position { .. } | UiKind::DateTime { .. }),
        ("look", "time") => matches!(n.kind, UiKind::DateTime { .. }),
        ("look", "when") => matches!(n.kind, UiKind::DateTime { .. }),
        ("now", "yes" | "no") => when(),
        ("first", clock) => with("now") && is_clock_time(clock),
        ("until", ms) => when() && ms.parse::<i64>().is_ok(),
        ("look", "chips") => matches!(n.kind, UiKind::Choice { .. }),
        _ => false,
    }
}

/// `HH:MM`, from 00:00 to 23:59.
fn is_clock_time(s: &str) -> bool {
    let two = |s: &str, below: u8| {
        s.len() == 2
            && s.bytes().all(|b| b.is_ascii_digit())
            && s.parse::<u8>().is_ok_and(|v| v < below)
    };
    s.split_once(':')
        .is_some_and(|(h, m)| two(h, 24) && two(m, 60))
}

/// A notice: a title and some text.
pub fn check_notice(n: &Notice) -> Vec<String> {
    let mut out = Vec::new();
    if n.title.trim().is_empty() {
        out.push("notice: the title is empty".to_string());
    }
    if n.text.trim().is_empty() {
        out.push(format!("notice {:?}: the text is empty", n.title));
    }
    out
}

/// A draft: positions on Earth, a route of at least two points, marks with
/// names, a note of at most 300 characters.
pub fn check_draft(d: &DraftProposal) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(note) = &d.note
        && note.chars().count() > 300
    {
        out.push("draft: the note is longer than 300 characters".to_string());
    }
    match &d.data {
        ProposedData::NewRoute(r) => {
            if r.name.trim().is_empty() {
                out.push("draft route: the name is empty".to_string());
            }
            if r.points.len() < 2 {
                out.push("draft route: a route needs at least 2 points".to_string());
            }
            if r.points.iter().any(|p| !in_range(p.lat_deg, p.lon_deg)) {
                out.push("draft route: a position is not on Earth".to_string());
            }
        }
        ProposedData::NewNamedRoute(r) => {
            if r.name.trim().is_empty() {
                out.push("draft route: the name is empty".to_string());
            }
            if r.points.len() < 2 {
                out.push("draft route: a route needs at least 2 points".to_string());
            }
            // Positions and ETAs: the host refuses a bad one, so a plugin
            // that sends one gets an error; the kit says so in its report.
            if let Err(e) = dhruva_plugin_protocol::check_named_route(r) {
                out.push(format!("draft route: {e}"));
            }
            for (i, p) in r.points.iter().enumerate() {
                if p.note.as_ref().is_some_and(|n| {
                    n.chars().count() > dhruva_plugin_protocol::MAX_POINT_NOTE_CHARS
                }) {
                    out.push(format!(
                        "draft route: the note of point {} is longer than {} characters (it is cut)",
                        i + 1,
                        dhruva_plugin_protocol::MAX_POINT_NOTE_CHARS
                    ));
                }
            }
        }
        ProposedData::NewMarks(ms) => {
            if ms.is_empty() {
                out.push("draft marks: the list is empty".to_string());
            }
            for m in ms {
                if m.name.trim().is_empty() {
                    out.push("draft marks: a mark has no name".to_string());
                }
                if !in_range(m.at.lat_deg, m.at.lon_deg) {
                    out.push(format!("draft marks: {:?} is not on Earth", m.name));
                }
            }
        }
        ProposedData::NewTrack(t) => {
            if t.points.len() < 2 {
                out.push("draft track: a track needs at least 2 points".to_string());
            }
            if t.points.windows(2).any(|w| w[1].0 < w[0].0) {
                out.push("draft track: the times go backwards".to_string());
            }
            if t.points
                .iter()
                .any(|(_, p)| !in_range(p.lat_deg, p.lon_deg))
            {
                out.push("draft track: a position is not on Earth".to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_my_fields_is_known_on_the_root_only() {
        let mut child = UiNode::new("b", UiKind::Column, vec![]);
        child.hints = vec![("fields".into(), "mine".into())];
        let mut root = UiNode::new("a", UiKind::Column, vec![child]);
        root.hints = vec![("fields".into(), "mine".into())];
        let warned = unknown_hints("main", &root);
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(warned[0].contains("\"b\""), "{warned:?}");
        assert_eq!(unknown_hints_in("main", &root, false).len(), 2);
    }

    #[test]
    fn a_way_back_a_done_button_and_facts_are_known() {
        let count = |kind: UiKind, name: &str, value: &str| {
            let mut n = UiNode::new("a", kind, vec![]);
            n.hints = vec![(name.into(), value.into())];
            unknown_hints("main", &n).len()
        };
        let button = || UiKind::Button {
            label: "Saved".into(),
            style: ButtonStyle::Normal,
        };
        let rows = || UiKind::Rows {
            label: String::new(),
            rows: vec![],
            selected: None,
        };
        assert_eq!(count(button(), "nav", "back"), 0);
        assert_eq!(count(button(), "look", "done"), 0);
        assert_eq!(count(rows(), "look", "facts"), 0);
        assert_eq!(count(rows(), "nav", "back"), 1);
        assert_eq!(count(button(), "look", "facts"), 1);
        assert_eq!(count(button(), "nav", "more"), 0);
        assert_eq!(count(rows(), "nav", "more"), 1);
        assert_eq!(count(rows(), "look", "field"), 0);
        assert_eq!(count(button(), "look", "field"), 1);
        assert_eq!(count(button(), "look", "add"), 1);
    }

    #[test]
    fn a_board_has_columns_and_may_have_words() {
        let warned = |hints: &[(&str, &str)]| {
            let kind = UiKind::Rows {
                label: String::new(),
                rows: vec![],
                selected: None,
            };
            let mut n = UiNode::new("a", kind, vec![]);
            n.hints = hints
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            unknown_hints("main", &n).len()
        };
        let (board, columns) = (("look", "board"), ("columns", "3"));
        assert_eq!(warned(&[board, columns, ("words", "Out|In")]), 0);
        assert_eq!(warned(&[board]), 1);
        assert_eq!(warned(&[columns, ("words", "Out|In")]), 1);
    }

    #[test]
    fn the_hints_the_app_knows_are_not_named() {
        let area = |value: &str| {
            let kind = UiKind::Area {
                label: "Area".into(),
                at: None,
            };
            let mut n = UiNode::new("a", kind, vec![]);
            n.hints = vec![("area".into(), value.into())];
            unknown_hints("main", &n).len()
        };
        assert_eq!(area("view"), 0);
        assert_eq!(area("elsewhere"), 1);

        let button = |style| UiKind::Button {
            label: "Get".into(),
            style,
        };
        let rows = UiKind::Rows {
            label: String::new(),
            rows: vec![],
            selected: None,
        };
        let warned = |kind: &UiKind, name: &str, value: &str| {
            let mut n = UiNode::new("n", kind.clone(), vec![]);
            n.hints = vec![(name.into(), value.into())];
            unknown_hints("main", &n).len()
        };
        let normal = button(ButtonStyle::Normal);
        assert_eq!(warned(&normal, "pin", "bottom"), 0);
        assert_eq!(warned(&rows, "pin", "bottom"), 0);
        assert_eq!(warned(&normal, "pin", "top"), 1);
        assert_eq!(warned(&normal, "look", "quiet"), 0);
        // Only a normal button can be drawn quiet.
        assert_eq!(warned(&button(ButtonStyle::Primary), "look", "quiet"), 1);
        assert_eq!(warned(&rows, "opens", "more"), 0);
        assert_eq!(warned(&normal, "opens", "more"), 1);
        let save = UiKind::Button {
            label: "Save as route".into(),
            style: ButtonStyle::Primary,
        };
        assert_eq!(warned(&save, "saves", "route"), 0);
        assert_eq!(warned(&normal, "saves", "route"), 1);
        assert_eq!(warned(&rows, "saves", "route"), 1);
        assert_eq!(warned(&normal, "closes", "job"), 0);
        assert_eq!(warned(&rows, "closes", "job"), 1);
    }

    fn warned(kind: &UiKind, hints: &[(&str, &str)]) -> usize {
        let mut n = UiNode::new("n", kind.clone(), vec![]);
        n.hints = hints
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        unknown_hints("main", &n).len()
    }

    #[test]
    fn on_chart_is_known_on_a_panels_root_only() {
        let goes = |value: &str| {
            let mut n = UiNode::new("n", UiKind::Column, vec![]);
            n.hints = vec![("on-chart".into(), value.into())];
            n
        };
        assert!(unknown_hints("main", &goes("while-open")).is_empty());
        assert_eq!(unknown_hints("main", &goes("always")).len(), 1);
        let root = UiNode::new("root", UiKind::Column, vec![goes("while-open")]);
        assert_eq!(unknown_hints("main", &root).len(), 1);
        // A node sent on its own that is not the root.
        assert_eq!(
            unknown_hints_in("main", &goes("while-open"), false).len(),
            1
        );
    }

    #[test]
    fn the_time_a_panel_is_about_is_known_on_its_root_only() {
        let panel = |hints: &[(&str, &str)]| {
            let mut n = UiNode::new("n", UiKind::Column, vec![]);
            n.hints = hints
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            n
        };
        let warned = |hints: &[(&str, &str)]| unknown_hints("main", &panel(hints)).len();
        let (from, to) = (("time-from", "1000"), ("time-to", "5000"));
        let at = ("time-at", "track");
        assert_eq!(warned(&[from, to, at]), 0);
        // The layer needs no times, nor the times a layer.
        assert_eq!(warned(&[from, to]), 0);
        assert_eq!(warned(&[at]), 0);
        assert_eq!(warned(&[("time-at", "")]), 1);
        // Both, or neither.
        assert_eq!(warned(&[from]), 1);
        assert_eq!(warned(&[to]), 1);
        // Numbers from 1970 to 9999, the second after the first.
        for (a, b) in [
            ("soon", "5000"),
            ("-1", "5000"),
            ("5000", "1000"),
            ("5000", "5000"),
            ("1000", "253402300800000"),
        ] {
            assert_eq!(warned(&[("time-from", a), ("time-to", b)]), 2, "{a} {b}");
        }
        assert_eq!(
            warned(&[("time-from", "0"), ("time-to", "253402300799999")]),
            0
        );
        let root = UiNode::new("root", UiKind::Column, vec![panel(&[from, to, at])]);
        assert_eq!(unknown_hints("main", &root).len(), 3);
        // A node sent on its own that is not the root.
        assert_eq!(
            unknown_hints_in("main", &panel(&[from, to, at]), false).len(),
            3
        );
    }

    #[test]
    fn the_hints_for_rows_places_times_and_choices_are_known() {
        let rows = UiKind::Rows {
            label: String::new(),
            rows: vec![],
            selected: None,
        };
        let position = UiKind::Position {
            label: "From".into(),
            at: None,
            name: None,
        };
        let time = UiKind::DateTime {
            label: "Leave".into(),
            utc_ms: 0,
        };
        let choice = UiKind::Choice {
            label: "Boat".into(),
            options: vec![],
            selected: 0,
        };
        let all = [&rows, &position, &time, &choice];
        // Each hint and the kinds that take it.
        let table: [(&str, &str, &[&UiKind]); 9] = [
            ("look", "big", &[&rows]),
            ("columns", "1", &[&rows]),
            ("columns", "2", &[&rows]),
            ("columns", "3", &[&rows]),
            ("look", "row", &[&position, &time]),
            ("look", "chips", &[&choice]),
            ("look", "time", &[&time]),
            ("chart", "lines", &[&rows, &position]),
            // A place to drag while the layer shows.
            ("chart", "a", &[&rows, &position]),
        ];
        for (name, value, takes) in table {
            for kind in all {
                let want = usize::from(!takes.contains(&kind));
                assert_eq!(
                    warned(kind, &[(name, value)]),
                    want,
                    "{name}={value} on {kind:?}"
                );
            }
        }
        // Headings go with columns.
        assert_eq!(warned(&rows, &[("columns", "2"), ("heads", "A|B")]), 0);
        assert_eq!(warned(&rows, &[("heads", "A|B"), ("columns", "2")]), 0);
        assert_eq!(warned(&rows, &[("heads", "A|B")]), 1);
        assert_eq!(warned(&rows, &[("columns", "9"), ("heads", "A|B")]), 2);
        assert_eq!(warned(&rows, &[("columns", "2"), ("heads", "")]), 1);
        assert_eq!(warned(&choice, &[("columns", "2"), ("heads", "A")]), 2);
        // One node may have two looks.
        assert_eq!(warned(&time, &[("look", "row"), ("look", "time")]), 0);
        // Other values.
        for value in ["0", "4", "x", ""] {
            assert_eq!(warned(&rows, &[("columns", value)]), 1, "{value:?}");
        }
        assert_eq!(warned(&rows, &[("chart", "")]), 1);
        assert_eq!(warned(&position, &[("chart", "")]), 1);
        assert_eq!(warned(&choice, &[("look", "wide")]), 1);
    }

    #[test]
    fn fit_goes_on_big_rows_with_a_layer() {
        let rows = UiKind::Rows {
            label: String::new(),
            rows: vec![],
            selected: None,
        };
        let position = UiKind::Position {
            label: "From".into(),
            at: None,
            name: None,
        };
        let big = ("look", "big");
        assert_eq!(warned(&rows, &[big, ("fit", "route")]), 0);
        assert_eq!(warned(&rows, &[("fit", "route"), big]), 0);
        assert_eq!(warned(&rows, &[("fit", "route")]), 1);
        assert_eq!(warned(&rows, &[("look", "facts"), ("fit", "route")]), 1);
        assert_eq!(warned(&rows, &[big, ("fit", "")]), 1);
        // A board of figures to compare fits too.
        let board = [("look", "board"), ("columns", "3"), ("fit", "route")];
        assert_eq!(warned(&rows, &board), 0);
        // Without columns it is no board, and nothing to fit for.
        assert_eq!(warned(&rows, &[("look", "board"), ("fit", "route")]), 2);
        // Not a Rows: neither hint is known.
        assert_eq!(warned(&position, &[big, ("fit", "route")]), 2);
    }

    #[test]
    fn the_hints_for_the_choice_of_a_time_are_known() {
        let time = UiKind::DateTime {
            label: "Leave".into(),
            utc_ms: 0,
        };
        let choice = UiKind::Choice {
            label: "Boat".into(),
            options: vec![],
            selected: 0,
        };
        let when = ("look", "when");
        assert_eq!(warned(&time, &[when]), 0);
        assert_eq!(warned(&choice, &[when]), 1);
        for now in ["yes", "no"] {
            assert_eq!(warned(&time, &[when, ("now", now)]), 0);
            assert_eq!(warned(&time, &[("now", now), when]), 0);
            assert_eq!(warned(&time, &[("now", now)]), 1);
            assert_eq!(warned(&choice, &[("now", now)]), 1);
        }
        assert_eq!(warned(&time, &[when, ("now", "maybe")]), 1);
        let now = ("now", "yes");
        assert_eq!(warned(&time, &[when, now, ("first", "06:00")]), 0);
        assert_eq!(warned(&time, &[when, now, ("first", "23:59")]), 0);
        assert_eq!(warned(&time, &[when, ("first", "06:00")]), 1);
        for bad in ["6:00", "24:00", "06:60", "0600", "+6:00", ""] {
            assert_eq!(warned(&time, &[when, now, ("first", bad)]), 1, "{bad:?}");
        }
        assert_eq!(warned(&time, &[when, ("until", "1798761600000")]), 0);
        assert_eq!(warned(&time, &[("until", "1798761600000")]), 1);
        assert_eq!(warned(&time, &[when, ("until", "tomorrow")]), 1);
    }
}
