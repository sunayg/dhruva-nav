// SPDX-License-Identifier: GPL-3.0-or-later

//! The buttons plugins put on the chart (weather flow design §4.2). The
//! engine keeps each running plugin's last list and serves it to the app,
//! which decides where the buttons sit and when they are hidden.
//!
//! Change events to the app are at most ten a second, always with the latest
//! list.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use dhruva_plugin_protocol::{
    Cell, ChartButton as Sent, HostError, Level, MAX_BUTTON_CELLS, MAX_BUTTON_CHARS,
    MAX_CHART_BUTTONS, check_id,
};

use super::lock;
use super::panels::{EVENT_EVERY, Gate};
use super::services::strip_text;

/// The panel name a press on a button with no panel of its own comes in
/// under. A plugin may not offer a panel with this id.
pub const BUTTONS_PANEL: &str = "chart-buttons";

/// One button on the chart, as the app gets it.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartButton {
    pub plugin: String,
    pub id: String,
    pub label: Vec<Cell>,
    pub level: Level,
    /// The panel it opens. `None`: the press goes to the plugin.
    pub opens: Option<String>,
    /// Only shown when mid-chart is outside every field the plugin shows.
    pub outside_only: bool,
}

#[derive(Default)]
struct State {
    by_plugin: BTreeMap<String, Vec<Sent>>,
    gate: Gate,
}

#[derive(Default)]
pub struct Buttons {
    m: Mutex<State>,
}

/// The limits of one list, and its text made plain. The values in the cells
/// and the panels named are the caller's to check.
pub(super) fn check(buttons: &mut [Sent]) -> Result<(), HostError> {
    if buttons.len() > MAX_CHART_BUTTONS {
        return Err(HostError::TooLarge);
    }
    let mut ids: Vec<&str> = Vec::new();
    for b in buttons.iter_mut() {
        check_id(&b.id, "button").map_err(HostError::InvalidInput)?;
        let mut chars = 0;
        for cell in &mut b.label {
            if let Cell::Text(t) = cell {
                *t = strip_text(t);
                chars += t.chars().count();
            }
        }
        if b.label.len() > MAX_BUTTON_CELLS || chars > MAX_BUTTON_CHARS {
            return Err(HostError::TooLarge);
        }
    }
    for b in buttons.iter() {
        if ids.contains(&b.id.as_str()) {
            return Err(HostError::InvalidInput(
                "two buttons have the same id".into(),
            ));
        }
        ids.push(&b.id);
    }
    Ok(())
}

impl Buttons {
    /// A plugin's new list, already checked. True: tell the app now.
    pub(super) fn set(&self, plugin: &str, buttons: Vec<Sent>, now: Duration) -> bool {
        let mut g = lock(&self.m);
        if buttons.is_empty() {
            g.by_plugin.remove(plugin);
        } else {
            g.by_plugin.insert(plugin.to_string(), buttons);
        }
        g.gate.touch(now, EVENT_EVERY)
    }

    /// The plugin's buttons go. True: tell the app now.
    pub(super) fn clear_plugin(&self, plugin: &str, now: Duration) -> bool {
        let mut g = lock(&self.m);
        g.by_plugin.remove(plugin).is_some() && g.gate.touch(now, EVENT_EVERY)
    }

    /// What the app sees changed with no new list. True: tell it now.
    pub(super) fn touch(&self, now: Duration) -> bool {
        lock(&self.m).gate.touch(now, EVENT_EVERY)
    }

    /// Is there a change to tell now? Said once.
    pub(super) fn due(&self, now: Duration) -> bool {
        lock(&self.m).gate.due(now, EVENT_EVERY)
    }

    pub(super) fn next_due(&self) -> Option<Duration> {
        lock(&self.m).gate.next_due(EVENT_EVERY)
    }

    /// Every button, by plugin, each plugin's in the order it gave them.
    pub fn list(&self) -> Vec<ChartButton> {
        lock(&self.m)
            .by_plugin
            .iter()
            .flat_map(|(plugin, buttons)| {
                buttons.iter().map(move |b| ChartButton {
                    plugin: plugin.clone(),
                    id: b.id.clone(),
                    label: b.label.clone(),
                    level: b.level,
                    opens: b.opens.clone(),
                    outside_only: b.outside_only,
                })
            })
            .collect()
    }
}
