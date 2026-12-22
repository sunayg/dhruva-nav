// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin methods of [`Engine`].

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use dhruva_plugin_protocol::{
    ColourModeKind, HostError, MAX_SETTINGS_BYTES, Permission, UiAction, UiNode,
};

use super::panels::ActionError;
use super::{
    InstallOffer, NoticeView, PluginInfo, PluginState, PluginStore, PluginsStatus, UI_QUEUE_MAX,
    files, install, services,
};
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
        // A plugin that described its settings gets only what fits the
        // description, saved in its normal form (defaults filled in).
        let schema = self
            .plugin_manager()
            .and_then(|p| super::lock(&p.shared.schemas).get(id).cloned());
        let json = match schema {
            Some(schema) => {
                services::validate_settings(&schema, json).map_err(EngineError::InvalidInput)?
            }
            None => json.to_string(),
        };
        store.set_settings(id, &json)?;
        if let Some(p) = self.plugin_manager() {
            // A full command queue only means the running plugin hears of
            // the change at its next load: the store has it.
            p.settings_changed(id, json);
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

    /// Check a package file and describe it for the install screen. The
    /// file is read in a stream and never held whole. The offer waits
    /// 10 minutes; at most 4 wait at once.
    pub fn plugin_inspect(&self, path: &Path) -> Result<InstallOffer> {
        let mgr = self.plugin_mgr()?;
        install::inspect(&mgr, path)
    }

    /// Install or update what `plugin_inspect` offered. A different author
    /// key installs only with `accept_new_key`; a version that is not newer
    /// never installs.
    pub fn plugin_install(&self, token: u64, turn_on: bool, accept_new_key: bool) -> Result<()> {
        let mgr = self.plugin_mgr()?;
        install::install(&mgr, token, turn_on, accept_new_key)
    }

    /// Delete a plugin, its settings, its files and its compiled code. Its
    /// author key is kept.
    pub fn plugin_remove(&self, id: &str) -> Result<()> {
        let mgr = self.plugin_mgr()?;
        install::remove(&mgr, id)
    }

    pub fn plugin_set_on(&self, id: &str, on: bool) -> Result<()> {
        let mgr = self.plugin_mgr()?;
        install::set_on(&mgr, id, on)
    }

    /// Every installed plugin, for Settings → Plugins.
    pub fn plugins(&self) -> Vec<PluginInfo> {
        self.plugin_mgr()
            .map(|m| install::list(&m))
            .unwrap_or_default()
    }

    /// The master switch.
    pub fn plugins_set_master(&self, on: bool) {
        if let Ok(m) = self.plugin_mgr() {
            install::set_master(&m, on);
        }
    }

    pub fn plugin_revoke(&self, id: &str, p: Permission, revoked: bool) -> Result<()> {
        let mgr = self.plugin_mgr()?;
        install::revoke(&mgr, id, p, revoked)
    }

    /// Delete every compile cache; plugins compile again at their next load.
    pub fn plugins_clear_compiled(&self) {
        if let Ok(m) = self.plugin_mgr() {
            install::clear_compiled(&m);
        }
    }

    /// Why plugins are off as a whole, if they are: no host, a bad plugin
    /// database, a phone that cannot run generated code, plugins turned off
    /// after repeated host deaths. Kept here so a screen that opens after the
    /// notice was sent still finds it.
    pub fn plugins_off_reason(&self) -> Option<String> {
        self.plugin_manager().and_then(|p| {
            let s = p.status();
            s.error.or(s.notice)
        })
    }

    /// The current tree of one of a plugin's panels. The app asks for it
    /// when it gets `PluginEvent::PanelChanged`.
    pub fn plugin_panel(&self, id: &str, panel: &str) -> Option<UiNode> {
        self.plugin_manager()?.shared.panels.get(id, panel)
    }

    /// A person acted in a panel: it reaches the plugin as a call (`on-ui`),
    /// one at a time after what the plugin is doing. Refused if the plugin is
    /// not running, the panel or node is not there, the action does not fit
    /// the widget, or the plugin has 64 waiting ("plugin busy").
    pub fn plugin_ui(&self, id: &str, panel: &str, node: &str, action: UiAction) -> Result<()> {
        let m = self.plugin_mgr()?;
        match super::lock(&m.shared.states).get(id) {
            Some(PluginState::Running) => {}
            Some(_) => return Err(EngineError::InvalidInput("plugin is not running".into())),
            None => return Err(EngineError::NotFound),
        }
        m.shared
            .panels
            .check_action(id, panel, node, &action)
            .map_err(|e| match e {
                ActionError::NoPanel | ActionError::NoNode => EngineError::NotFound,
                ActionError::Misfit(why) => EngineError::InvalidInput(why.into()),
            })?;
        {
            let mut ui = super::lock(&m.shared.ui);
            let q = ui.entry(id.to_string()).or_default();
            if q.len() >= UI_QUEUE_MAX {
                return Err(EngineError::InvalidInput("plugin busy".into()));
            }
            q.push_back((panel.to_string(), node.to_string(), action));
        }
        m.shared.inbox.wake();
        Ok(())
    }

    /// The person picked a file for a plugin that asked (`PluginEvent::
    /// PickFile`, `req`), or cancelled (`path` is `None`). The engine opens
    /// that one file read-only (never through a link, only a plain file) and
    /// hands the host a handle to it; the plugin learns the file's name and
    /// nothing else about where it is. An answer for a `req` that nobody
    /// asked, or that the plugin stopped waiting for, is ignored.
    pub fn plugin_file_picked(&self, req: u64, path: Option<PathBuf>) {
        let result = match path {
            None => Ok(None),
            Some(p) => files::open_picked(&p).map(Some),
        };
        self.plugin_picked(req, result);
    }

    /// The same on Android, where the picker gives a handle, not a path. It
    /// must be a plain file open for reading only. The engine takes it over.
    pub fn plugin_file_picked_fd(&self, req: u64, fd: OwnedFd) {
        self.plugin_picked(req, files::check_picked(fd).map(Some));
    }

    fn plugin_picked(&self, req: u64, result: std::result::Result<Option<OwnedFd>, HostError>) {
        if let Some(m) = self.plugin_manager()
            && !m.file_picked(req, result)
        {
            eprintln!("dhruva: plugins: the answer of a file picker was dropped (busy)");
        }
    }

    /// Stop a plugin's running job. A message of its own to the host: it
    /// does not wait behind the call that runs the job.
    pub fn plugin_cancel_job(&self, id: &str, job: u64) {
        if let Some(m) = self.plugin_manager() {
            m.cancel_job(id, job);
        }
    }

    /// "Plugins may use the internet" (spec §10.2). Off, every plugin
    /// request and every download under way stops.
    pub fn plugins_set_internet(&self, on: bool) -> Result<()> {
        self.plugin_store()?.set_internet_on(on)?;
        Ok(())
    }

    /// Requests of a plugin the broker runs and holds back. Test hook.
    #[doc(hidden)]
    pub fn plugin_fetch_counts(&self, id: &str) -> (usize, usize) {
        self.plugin_manager().map_or((0, 0), |m| m.fetch_counts(id))
    }

    /// Start a job of a plugin: the engine has no way of its own before
    /// plugin commands exist. Test hook.
    #[doc(hidden)]
    pub fn plugin_test_start_job(&self, id: &str, job: u64, name: &str) {
        if let Some(m) = self.plugin_manager() {
            m.shared.inbox.push_ctl(super::supervisor::Cmd::TestJob {
                plugin: id.to_string(),
                job,
                name: name.to_string(),
            });
        }
    }

    /// Mute (or not) the sound of one plugin's notices. Saved in the plugin
    /// store, so it holds over a restart; the next notice reads it.
    pub fn plugin_mute_notices(&self, id: &str, muted: bool) -> Result<()> {
        let store = self.plugin_store()?;
        let mut row = store.get(id)?.ok_or(EngineError::NotFound)?;
        row.notices_muted = muted;
        store.upsert(&row)?;
        Ok(())
    }

    /// The latest notices shown (at most 50, oldest first), for a screen
    /// that opens after they were sent.
    pub fn plugin_notices(&self) -> Vec<NoticeView> {
        self.plugin_manager()
            .map(|m| m.shared.notices.latest())
            .unwrap_or_default()
    }

    /// Layer ids a running plugin offers. Test hook.
    #[doc(hidden)]
    pub fn plugin_offered_layers(&self, id: &str) -> Vec<String> {
        self.plugin_manager()
            .and_then(|m| super::lock(&m.shared.offered_layers).get(id).cloned())
            .unwrap_or_default()
    }

    fn plugin_mgr(&self) -> Result<std::sync::Arc<super::PluginManager>> {
        self.plugin_manager()
            .cloned()
            .ok_or_else(|| EngineError::InvalidInput("plugins are not available".into()))
    }

    fn plugin_store(&self) -> Result<std::sync::Arc<PluginStore>> {
        self.plugin_manager()
            .and_then(|p| p.store().cloned())
            .ok_or_else(|| EngineError::InvalidInput("plugins are not available".into()))
    }

    /// Changes of the boat's published state seen so far. Test hook.
    #[doc(hidden)]
    pub fn plugin_snapshot_generation(&self) -> u64 {
        self.plugin_manager()
            .map_or(0, |m| super::lock(&m.shared.snapshot).generation)
    }

    /// Where plugin log lines go besides standard error. Test hook.
    #[doc(hidden)]
    pub fn plugin_set_log_sink(&self, sink: std::sync::Arc<dyn Fn(&str) + Send + Sync>) {
        if let Some(m) = self.plugin_manager() {
            *super::lock(&m.shared.log_sink) = Some(sink);
        }
    }

    /// Make every plugin navigation read take `ms` longer. Test hook.
    #[doc(hidden)]
    pub fn plugin_set_nav_delay_ms(&self, ms: u64) {
        self.nav_pub().set_test_delay_ms(ms);
    }

    /// Replace the reading of the free space (bytes) on the disk that holds
    /// the plugins' data. Test hook.
    #[doc(hidden)]
    pub fn plugin_set_free_space(&self, f: std::sync::Arc<dyn Fn() -> u64 + Send + Sync>) {
        if let Some(m) = self.plugin_manager() {
            *super::lock(&m.shared.free_space) = Some(f);
        }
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
