// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin methods of [`Engine`].

use dhruva_plugin_protocol::{ColourModeKind, MAX_SETTINGS_BYTES};

use super::{PluginState, PluginStore, PluginsStatus};
use crate::engine::Engine;
use crate::error::EngineError;

type Result<T> = std::result::Result<T, EngineError>;

impl Engine {
    /// The app is in front (true) or in the background. In the background
    /// plugins are paused, no heartbeat runs and a dead host is not
    /// restarted; none of that is ever a fault (spec §6.2).
    pub fn set_foreground(&self, fg: bool) {
        if let Some(p) = self.plugin_manager() {
            p.set_foreground(fg);
        }
    }

    /// Every installed plugin and what it is doing.
    pub fn plugin_states(&self) -> Vec<(String, PluginState)> {
        self.plugin_manager()
            .map(|p| p.states())
            .unwrap_or_default()
    }

    pub fn plugins_status(&self) -> PluginsStatus {
        self.plugin_manager()
            .map(|p| p.status())
            .unwrap_or_default()
    }

    /// Save a plugin's settings and tell it (every plugin gets
    /// `SettingsChanged`, whether it asked or not).
    pub fn plugin_set_settings(&self, id: &str, json: &str) -> Result<()> {
        let store = self.plugin_store()?;
        if json.len() > MAX_SETTINGS_BYTES {
            return Err(EngineError::InvalidInput("settings are too large".into()));
        }
        serde_json::from_str::<serde_json::Value>(json)
            .map_err(|e| EngineError::InvalidInput(format!("settings are not JSON: {e}")))?;
        if store.get(id)?.is_none() {
            return Err(EngineError::NotFound);
        }
        store.set_settings(id, json)?;
        if let Some(p) = self.plugin_manager() {
            // A full command queue only means the running plugin hears of
            // the change at its next load: the store has it.
            p.settings_changed(id, json.to_string());
        }
        Ok(())
    }

    /// Turn a plugin on again after strikes or a safe start.
    pub fn plugin_turn_on(&self, id: &str) -> Result<()> {
        let store = self.plugin_store()?;
        if store.get(id)?.is_none() {
            return Err(EngineError::NotFound);
        }
        match self.plugin_manager() {
            Some(p) if p.turn_on(id) => Ok(()),
            _ => Err(EngineError::InvalidInput("plugins are busy".into())),
        }
    }

    fn plugin_store(&self) -> Result<std::sync::Arc<PluginStore>> {
        self.plugin_manager()
            .and_then(|p| p.store().cloned())
            .ok_or_else(|| EngineError::InvalidInput("plugins are not available".into()))
    }

    /// Returns once the supervisor has seen everything sent before and
    /// looked at its timers. Test hook.
    #[doc(hidden)]
    pub fn plugins_barrier(&self) {
        if let Some(p) = self.plugin_manager() {
            p.barrier();
        }
    }

    /// Pongs the supervisor has handled. Test hook.
    #[doc(hidden)]
    pub fn plugin_pongs(&self) -> u64 {
        self.plugin_manager().map_or(0, |p| p.pongs())
    }

    pub fn plugin_set_colour_mode(&self, mode: ColourModeKind) {
        if let Some(p) = self.plugin_manager() {
            p.set_colour_mode(mode);
        }
    }
}
