// SPDX-License-Identifier: GPL-3.0-or-later

//! The buttons plugins have on a tapped place (design 2026-12-29 §6):
//! a command that takes a position and is not a job is one. A press reaches
//! the plugin as `on-ui` in the panel [`PLACE_PANEL`].

use dhruva_plugin_protocol::CommandInfo;
pub use dhruva_plugin_protocol::PLACE_PANEL;

/// Most place buttons one plugin has: the first it offers.
const MAX_PLACE_BUTTONS: usize = 2;

/// One button in the sheet of a tapped place, as the app gets it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceButton {
    pub plugin: String,
    pub command: String,
    pub title: String,
}

/// The place buttons of one running plugin, under its name (the list is
/// sorted by it).
pub(crate) struct Offered {
    pub name: String,
    pub buttons: Vec<PlaceButton>,
}

/// The buttons among a plugin's commands, in the order it offered them.
pub(super) fn of(plugin: &str, commands: &[CommandInfo]) -> Vec<PlaceButton> {
    commands
        .iter()
        .filter(|c| c.takes_position && !c.is_job)
        .take(MAX_PLACE_BUTTONS)
        .map(|c| PlaceButton {
            plugin: plugin.to_string(),
            command: c.name.clone(),
            title: c.title.clone(),
        })
        .collect()
}
