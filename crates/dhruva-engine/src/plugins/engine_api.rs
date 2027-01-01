// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin methods of [`Engine`].

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use dhruva_plugin_protocol::{
    Bbox, ColourModeKind, HostError, Level, MAX_LABEL_CHARS, MAX_SETTINGS_BYTES, Permission,
    PickedPlace, UiAction, UiNode,
};

use super::StoppedPanel;
use super::jobs::JobView;
use super::panels::ActionError;
use super::view_box::ViewBox;
use super::{
    InstallOffer, NoticeView, PluginEvent, PluginInfo, PluginLayerInfo, PluginState, PluginStore,
    PluginsStatus, UI_QUEUE_MAX, files, install, services,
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

    /// The field store plugins publish into (G15). `None` when the engine
    /// runs without a plugin system.
    pub fn plugin_fields(&self) -> Option<std::sync::Arc<super::fields::FieldStore>> {
        self.plugin_manager().map(|m| m.fields().clone())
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

    /// The settings page a running plugin described (its JSON schema), or
    /// `None` while it has none (not loaded, or it has no settings).
    pub fn plugin_settings_schema(&self, id: &str) -> Option<String> {
        self.plugin_manager()
            .and_then(|p| super::lock(&p.shared.schemas).get(id).cloned())
    }

    /// The plugin's saved settings as JSON. What was never saved is the
    /// defaults of its settings page, or `{}` when it has none.
    pub fn plugin_settings(&self, id: &str) -> Result<String> {
        let store = self.plugin_store()?;
        if store.get(id)?.is_none() {
            return Err(EngineError::NotFound);
        }
        let saved = store.settings(id).unwrap_or_else(|| "{}".to_string());
        Ok(match self.plugin_settings_schema(id) {
            // The saved text already fits the page it was saved under; a
            // changed page fills in or fails and shows what is saved.
            Some(schema) => services::validate_settings(&schema, &saved).unwrap_or(saved),
            None => saved,
        })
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

    /// The panels the running plugins offer, as (plugin, panel, title,
    /// listed in the Menu), sorted.
    pub fn plugin_panel_list(&self) -> Vec<(String, String, String, bool)> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let mut out: Vec<(String, String, String, bool)> = super::lock(&m.shared.offered_panels)
            .iter()
            .flat_map(|(plugin, panels)| {
                panels.iter().map(move |(id, title, menu)| {
                    (plugin.clone(), id.clone(), title.clone(), *menu)
                })
            })
            .collect();
        out.sort();
        out
    }

    /// The Menu panels of plugins the engine stopped or turned off (not of
    /// one the person switched off), sorted.
    pub fn plugin_stopped_panels(&self) -> Vec<StoppedPanel> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let states = super::lock(&m.shared.states).clone();
        let mut out = Vec::new();
        for (plugin, panels) in super::lock(&m.shared.stopped_panels).iter() {
            let Some(state) = states.get(plugin) else {
                continue;
            };
            let low_storage = matches!(
                state,
                PluginState::Stopped { reason } if reason == super::DISK_LOW_REASON
            );
            for (panel, title, _menu) in panels {
                out.push(StoppedPanel {
                    plugin: plugin.clone(),
                    panel: panel.clone(),
                    title: title.clone(),
                    state: state.clone(),
                    low_storage,
                });
            }
        }
        out.sort_by(|a, b| (&a.plugin, &a.panel).cmp(&(&b.plugin, &b.panel)));
        out
    }

    /// The person's one switch for a plugin: on until they say otherwise.
    /// A plugin whose drawing goes with its panel has no switch: on.
    pub fn plugin_shown(&self, plugin: &str) -> bool {
        self.plugin_manager()
            .is_none_or(|m| m.fields().goes_with_panel(plugin) || !m.fields().is_hidden(plugin))
    }

    /// Whether what `plugin` draws is on the chart now. For one whose
    /// drawing goes with its panel
    /// ([`plugin_goes_with_panel`](Self::plugin_goes_with_panel)): while its
    /// panel is open. For any other: while the person's switch is on.
    pub fn plugin_on_chart(&self, plugin: &str) -> bool {
        self.plugin_manager()
            .is_none_or(|m| m.fields().draws(plugin))
    }

    /// Whether a panel of `plugin` said that its drawing goes with it (hint
    /// `on-chart` = `while-open` on the root of the panel's tree).
    pub fn plugin_goes_with_panel(&self, plugin: &str) -> bool {
        self.plugin_manager()
            .is_some_and(|m| m.fields().goes_with_panel(plugin))
    }

    /// Which plugin's panel the person has open. Cheap when nothing changed.
    /// Not kept over restarts.
    pub fn set_open_plugin_panel(&self, plugin: Option<&str>) {
        let Some(m) = self.plugin_manager() else {
            return;
        };
        for id in m.fields().set_open_panel(plugin) {
            m.shared
                .inbox
                .push_ctl(super::supervisor::Cmd::ShownChanged(id));
        }
        // A panel that is alone changes what others draw.
        if m.fields().has_notices() {
            m.shared
                .inbox
                .push_ctl(super::supervisor::Cmd::FieldNotices);
        }
    }

    /// Turn a plugin's fields, layers and buttons on or off. Kept over
    /// restarts. A job the person starts that calls `fields.show` turns it
    /// on again.
    pub fn set_plugin_shown(&self, plugin: &str, on: bool) -> Result<()> {
        let m = self.plugin_mgr()?;
        let store = m
            .store()
            .ok_or_else(|| EngineError::InvalidInput("plugins are not available".into()))?;
        if store.get(plugin)?.is_none() {
            return Err(EngineError::NotFound);
        }
        store.set_shown(plugin, on)?;
        m.fields().set_hidden(plugin, !on);
        m.shared
            .inbox
            .push_ctl(super::supervisor::Cmd::ShownChanged(plugin.to_string()));
        Ok(())
    }

    /// The boxes of the fields a plugin has on the chart, date-line parts
    /// apart: of those with data at the chart time, if any has.
    pub fn shown_areas(&self, plugin: &str) -> Vec<Bbox> {
        let at = self.field_time_ms();
        self.plugin_manager()
            .map_or_else(Vec::new, |m| m.fields().shown_areas(plugin, at))
    }

    /// Whether anything `plugin` draws on the chart touches the view, or it
    /// draws nothing: what its chart buttons are shown by. It draws the
    /// features of its layers, whatever their time and whether the person
    /// switched a layer off (a button may be the way back), and its fields
    /// ([`Engine::shown_areas`]). The view runs east from `west_deg` to
    /// `east_deg`, which may pass 180 (or be under `west_deg`, across the
    /// date line). True for a view that says nothing. Cheap: called on
    /// every move of the chart.
    pub fn plugin_in_view(
        &self,
        plugin: &str,
        west_deg: f64,
        south_deg: f64,
        east_deg: f64,
        north_deg: f64,
    ) -> bool {
        let Some(view) = ViewBox::new(west_deg, south_deg, east_deg, north_deg) else {
            return true;
        };
        let Some(m) = self.plugin_manager() else {
            return true;
        };
        let areas = self.shown_areas(plugin);
        let field_in_view = areas.iter().any(|a| {
            // A box of bad numbers hides nothing.
            ViewBox::new(a.west_deg, a.south_deg, a.east_deg, a.north_deg)
                .is_none_or(|a| a.touches(&view))
        });
        field_in_view
            || match m.shared.layers.in_view(plugin, &view) {
                Some(in_view) => in_view,
                None => areas.is_empty(),
            }
    }

    /// The buttons running plugins put on the chart, by plugin, each in the
    /// order its plugin gave them. The app asks when it gets
    /// `PluginEvent::ChartButtonsChanged`. While a panel with the hint
    /// `fields` = `mine` is open, other plugins that show fields keep only
    /// their warnings.
    pub fn plugin_chart_buttons(&self) -> Vec<super::ChartButton> {
        self.plugin_manager().map_or_else(Vec::new, |m| {
            let mut buttons = m.shared.buttons.list();
            let kept_back = m.fields().buttons_kept_back();
            buttons.retain(|b| {
                m.fields().draws(&b.plugin)
                    && (b.level == Level::Warning || !kept_back.contains(&b.plugin))
            });
            buttons
        })
    }

    /// A person pressed a button on the chart. One that opens a panel is the
    /// app's to open; any other reaches the plugin as `on-ui` in the panel
    /// `chart-buttons`, with the button's id as the node.
    pub fn plugin_press_chart_button(&self, plugin: &str, id: &str) -> Result<()> {
        let m = self.plugin_mgr()?;
        let button = m
            .shared
            .buttons
            .list()
            .into_iter()
            .find(|b| b.plugin == plugin && b.id == id)
            .ok_or(EngineError::NotFound)?;
        if button.opens.is_some() {
            return Ok(());
        }
        let panel = super::chart_buttons::BUTTONS_PANEL;
        self.queue_ui(plugin, panel, id, UiAction::Press, false)
    }

    /// The buttons running plugins have on a tapped place: by plugin name,
    /// each plugin's in the order it offered the commands.
    pub fn plugin_place_buttons(&self) -> Vec<super::PlaceButton> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let offered = super::lock(&m.shared.place_buttons);
        let mut plugins: Vec<_> = offered.iter().collect();
        plugins.sort_by_key(|(id, o)| (&o.name, *id));
        plugins
            .into_iter()
            .flat_map(|(_, o)| o.buttons.iter().cloned())
            .collect()
    }

    /// A person pressed a plugin's button on a tapped place (`name`: the
    /// mark's, if they tapped one). It reaches the plugin as `on-ui` in the
    /// panel `chart-place`, with the command as the node, and counts as any
    /// press.
    pub fn plugin_press_place(
        &self,
        plugin: &str,
        command: &str,
        at: dhruva_core::LatLon,
        name: Option<String>,
    ) -> Result<()> {
        let invalid = |why: &str| Err(EngineError::InvalidInput(why.into()));
        let on_globe = |v: f64, limit: f64| v.is_finite() && v.abs() <= limit;
        if !on_globe(at.lat, 90.0) || !on_globe(at.lon, 180.0) {
            return invalid("that position is off the globe");
        }
        if name
            .as_ref()
            .is_some_and(|n| n.chars().count() > MAX_LABEL_CHARS)
        {
            return invalid("that name is too long");
        }
        // Only a running plugin has buttons listed.
        if !self
            .plugin_place_buttons()
            .iter()
            .any(|b| b.plugin == plugin && b.command == command)
        {
            return Err(EngineError::NotFound);
        }
        let place = PickedPlace {
            at: dhruva_plugin_protocol::LatLon {
                lat_deg: at.lat,
                lon_deg: at.lon,
            },
            name,
        };
        let panel = super::place_buttons::PLACE_PANEL;
        self.queue_ui(plugin, panel, command, UiAction::SetPosition(place), false)
    }

    /// One thing a person did, for the plugin to hear in its turn.
    fn queue_ui(
        &self,
        id: &str,
        panel: &str,
        node: &str,
        action: UiAction,
        saves: bool,
    ) -> Result<()> {
        let m = self.plugin_mgr()?;
        {
            let mut ui = super::lock(&m.shared.ui);
            let q = ui.entry(id.to_string()).or_default();
            if q.len() >= UI_QUEUE_MAX {
                return Err(EngineError::InvalidInput("plugin busy".into()));
            }
            q.push_back(super::UiCall {
                panel: panel.to_string(),
                node: node.to_string(),
                action,
                saves,
            });
        }
        m.shared.inbox.wake();
        Ok(())
    }

    /// A person acted in a panel: it reaches the plugin as a call (`on-ui`),
    /// one at a time after what the plugin is doing. Refused if the plugin is
    /// not running, the panel or node is not there, the action does not fit
    /// the widget, or the plugin has 64 waiting ("plugin busy").
    pub fn plugin_ui(&self, id: &str, panel: &str, node: &str, action: UiAction) -> Result<()> {
        self.act_in_panel(id, panel, node, action, None)
    }

    /// A person pressed a button that says it saves a route (hint `saves` =
    /// `route`), and `label` is what the app showed on it. It is checked and
    /// sent as [`Engine::plugin_ui`] with `Press`. It counts as a press that
    /// saves only if the button as it is now has the hint, has that label
    /// and the label's first word is "Save"; otherwise it is an ordinary
    /// press. A route the plugin proposes while it hears of a press that
    /// saves is saved without a second yes (`PluginEvent::DraftToSave`).
    pub fn plugin_press_save(
        &self,
        plugin: &str,
        panel: &str,
        node: &str,
        label: &str,
    ) -> Result<()> {
        self.act_in_panel(plugin, panel, node, UiAction::Press, Some(label))
    }

    fn act_in_panel(
        &self,
        id: &str,
        panel: &str,
        node: &str,
        action: UiAction,
        shown: Option<&str>,
    ) -> Result<()> {
        let m = self.plugin_mgr()?;
        match super::lock(&m.shared.states).get(id) {
            Some(PluginState::Running) => {}
            Some(_) => return Err(EngineError::InvalidInput("plugin is not running".into())),
            None => return Err(EngineError::NotFound),
        }
        let saves = match m.shared.panels.check_press(id, panel, node, &action, shown) {
            Ok(saves) => saves,
            Err(ActionError::Off) => return Ok(()),
            Err(ActionError::NoPanel | ActionError::NoNode) => return Err(EngineError::NotFound),
            Err(ActionError::Misfit(why)) => return Err(EngineError::InvalidInput(why.into())),
        };
        self.queue_ui(id, panel, node, action, saves)
    }

    /// The row a tap on the chart at `at` means, if any: a list of a running
    /// plugin's panel names a layer (hint `chart`), and the nearest feature
    /// of that layer with a row's id, within `radius_px` at `zoom`, is it.
    /// A layer that is not drawn and a greyed-out list never take a tap.
    /// The app then sends the usual row pick.
    pub fn plugin_pick_at(
        &self,
        at: dhruva_core::LatLon,
        zoom: f64,
        radius_px: f64,
    ) -> Option<super::PanelPick> {
        let numbers = [at.lat, at.lon, zoom, radius_px];
        if !numbers.iter().all(|v| v.is_finite()) || radius_px < 0.0 {
            return None;
        }
        let m = self.plugin_manager()?;
        let at_ms = self.chart_ms_or(None);
        let mut best: Option<(f64, super::PanelPick)> = None;
        for list in m.shared.panels.chart_lists() {
            let (plugin, panel) = (&list.plugin, &list.panel);
            if !self.panel_heard(plugin, panel) || !self.layer_drawn(plugin, &list.layer) {
                continue;
            }
            let ids = list.rows.iter().map(String::as_str).collect();
            let found =
                m.shared
                    .layers
                    .nearest(plugin, &list.layer, &ids, at, zoom, radius_px, at_ms);
            if let Some((d, row)) = found
                && best.as_ref().is_none_or(|(b, _)| d < *b)
            {
                let pick = super::PanelPick {
                    plugin: list.plugin,
                    panel: list.panel,
                    node: list.node,
                    row,
                };
                best = Some((d, pick));
            }
        }
        best.map(|(_, pick)| pick)
    }

    /// The times a panel is about (hints `time-from` and `time-to` on its
    /// root): while it is open the time bar runs between them. `None`: the
    /// plugin does not run, or the panel says no such thing.
    pub fn plugin_time_span(&self, plugin: &str, panel: &str) -> Option<(i64, i64)> {
        if !self.panel_heard(plugin, panel) {
            return None;
        }
        self.plugin_manager()?
            .shared
            .panels
            .time_span(plugin, panel)
    }

    /// The chart time that a tap at `at` means, if any: the root of the
    /// panel names a timed layer (hint `time-at`), and one of its points, or
    /// the way between two whose ranges follow on, is within `radius_px` at
    /// `zoom`, at whatever time it is shown. Kept inside the panel's time
    /// span if it has one. A layer that is not drawn never takes a tap.
    /// None too where a row of the panel's chart list is drawn more than
    /// 4 px nearer than that and does not run through the places the time
    /// came from: the tap is that row's.
    pub fn plugin_time_near(
        &self,
        plugin: &str,
        panel: &str,
        at: dhruva_core::LatLon,
        zoom: f64,
        radius_px: f64,
    ) -> Option<i64> {
        let numbers = [at.lat, at.lon, zoom, radius_px];
        if !numbers.iter().all(|v| v.is_finite()) || radius_px < 0.0 {
            return None;
        }
        if !self.panel_heard(plugin, panel) {
            return None;
        }
        let m = self.plugin_manager()?;
        let layer = m.shared.panels.root_hint(plugin, panel, "time-at")?;
        if !self.layer_drawn(plugin, &layer) {
            return None;
        }
        let at_ms = self.chart_ms_or(None);
        let hit = m
            .shared
            .layers
            .time_near(plugin, &layer, at, zoom, radius_px, at_ms)?;
        // A row this much nearer, as another route's line: the tap is its.
        let listed = m.shared.panels.chart_lists();
        let nearer_row = listed
            .iter()
            .filter(|l| l.plugin == plugin && l.panel == panel)
            .filter(|l| self.layer_drawn(plugin, &l.layer))
            .any(|l| {
                let ids = l.rows.iter().map(String::as_str).collect();
                let layers = &m.shared.layers;
                layers.nearer_line(plugin, &l.layer, &ids, at, zoom, radius_px, at_ms, &hit)
            });
        if nearer_row {
            return None;
        }
        Some(match m.shared.panels.time_span(plugin, panel) {
            Some((from, to)) => hit.time_ms.clamp(from, to),
            None => hit.time_ms,
        })
    }

    /// Whether the plugin runs and offers this panel.
    fn panel_heard(&self, plugin: &str, panel: &str) -> bool {
        let Some(m) = self.plugin_manager() else {
            return false;
        };
        let running = super::lock(&m.shared.states).get(plugin) == Some(&PluginState::Running);
        running
            && self
                .plugin_panel_list()
                .iter()
                .any(|o| o.0 == plugin && o.1 == panel)
    }

    /// Whether the layer is on the chart: the plugin draws and the layer is
    /// switched on.
    fn layer_drawn(&self, plugin: &str, layer: &str) -> bool {
        self.plugin_manager().is_some_and(|m| {
            m.fields().draws(plugin)
                && m.store()
                    .map(|s| s.layer_pref(plugin, layer))
                    .unwrap_or_default()
                    .on
        })
    }

    /// The places a person can drag on the chart: a place of a running
    /// plugin's panel names a layer (hint `chart`), and that layer is drawn.
    /// A greyed-out place is left out. A drag ends in the usual
    /// `set-position`.
    pub fn plugin_places(&self) -> Vec<super::PluginPlace> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let offered = self.plugin_panel_list();
        let states = super::lock(&m.shared.states).clone();
        m.shared
            .panels
            .chart_places()
            .into_iter()
            .filter(|p| {
                states.get(&p.plugin) == Some(&PluginState::Running)
                    && offered.iter().any(|o| o.0 == p.plugin && o.1 == p.panel)
                    && m.fields().draws(&p.plugin)
                    && m.shared.layers.stats(&p.plugin, &p.layer).is_some()
                    && m.store()
                        .map(|s| s.layer_pref(&p.plugin, &p.layer))
                        .unwrap_or_default()
                        .on
                    && p.at.lat_deg.is_finite()
                    && p.at.lon_deg.is_finite()
                    && p.at.lat_deg.abs() <= 90.0
                    && p.at.lon_deg.abs() <= 180.0
            })
            .map(|p| super::PluginPlace {
                plugin: p.plugin,
                panel: p.panel,
                node: p.node,
                label: p.label,
                at: dhruva_core::LatLon {
                    lat: p.at.lat_deg,
                    lon: p.at.lon_deg,
                },
            })
            .collect()
    }

    /// The box round what a plugin has drawn in one of its layers, whatever
    /// the time; `west > east` crosses 180°. `None` for a layer that is
    /// empty, unknown, switched off or not drawn.
    pub fn plugin_layer_bounds(&self, plugin: &str, layer: &str) -> Option<dhruva_core::Bounds> {
        let m = self.plugin_manager()?;
        let drawn = m.fields().draws(plugin)
            && m.store()
                .map(|s| s.layer_pref(plugin, layer))
                .unwrap_or_default()
                .on;
        if !drawn {
            return None;
        }
        m.shared.layers.bounds(plugin, layer)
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

    fn plugin_picked(
        &self,
        req: u64,
        result: std::result::Result<Option<files::Picked>, HostError>,
    ) {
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

    /// The jobs people started in plugin panels, at most one a plugin: those
    /// that wait or run first, then the newest. The app asks for it when it
    /// gets `PluginEvent::JobsChanged`.
    pub fn plugin_jobs(&self) -> Vec<JobView> {
        self.plugin_manager()
            .map_or_else(Vec::new, |m| m.shared.jobs.list())
    }

    /// The person is done with a job that ended: it leaves the list. One that
    /// waits or runs stays (cancel it instead).
    pub fn plugin_dismiss_job(&self, id: &str, job: u64) {
        if let Some(m) = self.plugin_manager()
            && m.shared.jobs.dismiss(id, job)
        {
            m.shared.inbox.wake();
        }
    }

    /// Whether the master switch is on (on by default). Off when plugins
    /// have no database: none can run then.
    pub fn plugins_master_on(&self) -> bool {
        self.plugin_store().is_ok_and(|s| s.master_on())
    }

    /// Whether "Plugins may use the internet" is on (on by default). Off
    /// when the plugin database is missing or unreadable.
    pub fn plugins_internet_on(&self) -> bool {
        self.plugin_store().is_ok_and(|s| s.internet_on())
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

    /// Picked files a plugin has open in the engine. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn plugin_picked_open(&self, id: &str) -> usize {
        self.plugin_manager().map_or(0, |m| m.picked_open(id))
    }

    /// The bytes the plugin's quota count holds. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn plugin_quota_stored(&self, id: &str) -> Option<u64> {
        self.plugin_manager().and_then(|m| m.quota_stored(id))
    }

    /// Nothing runs or waits on the file workers. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn plugin_file_pool_idle(&self) -> bool {
        self.plugin_manager().is_none_or(|m| m.file_pool_idle())
    }

    /// Nothing runs or waits on the chart worker. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn plugin_chart_pool_idle(&self) -> bool {
        self.plugin_manager().is_none_or(|m| m.chart_pool_idle())
    }

    /// Chart calls of a plugin that run and wait. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn plugin_chart_counts(&self, id: &str) -> (usize, usize) {
        self.plugin_manager().map_or((0, 0), |m| m.chart_counts(id))
    }

    /// File tasks of a plugin that run and wait. Test hook.
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn plugin_file_counts(&self, id: &str) -> (usize, usize) {
        self.plugin_manager().map_or((0, 0), |m| m.file_counts(id))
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

    /// Every plugin layer: what the rows under Layers show. A plugin stopped by
    /// a fault keeps its layers, marked `stopped`; one turned off has none.
    pub fn plugin_layers(&self) -> Vec<PluginLayerInfo> {
        self.plugin_layers_at(None)
    }

    /// The engine's wall clock in UTC milliseconds (a test's clock in
    /// tests): the chart time when it is not moved.
    pub(super) fn plugin_now_ms(&self) -> i64 {
        self.plugin_manager()
            .map_or(0, |m| m.shared.drafts.now().timestamp_millis())
    }

    /// [`plugin_layers`](Self::plugin_layers) for a time: `None` is the chart
    /// time ([`Engine::chart_time`]). A time-based layer's `time_state` is
    /// the one at that time.
    pub fn plugin_layers_at(&self, chart_time_ms: Option<i64>) -> Vec<PluginLayerInfo> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let at_ms = self.chart_ms_or(chart_time_ms);
        let states = super::lock(&m.shared.states).clone();
        m.shared
            .layers
            .list()
            .into_iter()
            .map(|(plugin, layer, name)| {
                let pref = m
                    .store()
                    .map(|s| s.layer_pref(&plugin, &layer))
                    .unwrap_or_default();
                let stopped = matches!(
                    states.get(&plugin),
                    Some(PluginState::Stopped { .. } | PluginState::TurnedOff { .. })
                );
                let (timed, time_state) = m.shared.layers.time_state(&plugin, &layer, at_ms);
                PluginLayerInfo {
                    plugin,
                    layer,
                    name,
                    on: pref.on,
                    opacity: pref.opacity,
                    stopped,
                    timed,
                    time_state,
                }
            })
            .collect()
    }

    /// One tile of a plugin layer as a `DDL3` draw list whose colour ids
    /// index [`Engine::plugin_palette`], for the colour mode the app last
    /// told the plugins of. `None`: nothing in the tile, the layer is off or
    /// not there, or the tile took over 500 ms (it is then logged, not
    /// kept). Never touches the chart's caches, and never waits for a
    /// plugin: the layer is already in the engine.
    pub fn plugin_layer_tile(
        &self,
        plugin: &str,
        layer: &str,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
    ) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
        self.plugin_layer_tile_at(plugin, layer, z, x, y, px_per_mm, None)
    }

    /// [`plugin_layer_tile`](Self::plugin_layer_tile) at a time: `None` is
    /// the chart time. A time-based layer draws only the features whose
    /// range holds that time.
    #[allow(clippy::too_many_arguments)]
    pub fn plugin_layer_tile_at(
        &self,
        plugin: &str,
        layer: &str,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        chart_time_ms: Option<i64>,
    ) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
        let night = self
            .plugin_manager()
            .is_some_and(|m| m.shared.layers.night());
        let at_ms = self.chart_ms_or(chart_time_ms);
        self.plugin_layer_tile_mode(plugin, layer, z, x, y, px_per_mm, night, at_ms)
    }

    /// The times the time bar steps through for one time-based layer: its
    /// distinct `from-ms` times, sorted, at most 500 (more are thinned
    /// evenly, the first and the last kept). Empty for a plain layer.
    pub fn plugin_layer_times(&self, plugin: &str, layer: &str) -> Vec<i64> {
        self.plugin_manager()
            .map(|m| m.shared.layers.times(plugin, layer))
            .unwrap_or_default()
    }

    /// The steps of every plugin layer that is on, together: sorted,
    /// without repeats, at most 500 (thinned evenly like one layer's).
    pub fn plugin_time_steps(&self) -> Vec<i64> {
        let mut all: Vec<i64> = self
            .plugin_layers()
            .into_iter()
            .filter(|l| l.on && l.timed && self.plugin_on_chart(&l.plugin))
            .flat_map(|l| self.plugin_layer_times(&l.plugin, &l.layer))
            .collect();
        all.sort_unstable();
        all.dedup();
        super::layers::thin_steps(all)
    }

    #[allow(clippy::too_many_arguments)]
    fn plugin_layer_tile_mode(
        &self,
        plugin: &str,
        layer: &str,
        z: u8,
        x: u32,
        y: u32,
        px_per_mm: f32,
        night: bool,
        at_ms: i64,
    ) -> Result<Option<std::sync::Arc<Vec<u8>>>> {
        let tile = crate::engine::checked_tile(z, x, y)?;
        let Some(m) = self.plugin_manager() else {
            return Ok(None);
        };
        let pref = m
            .store()
            .map(|s| s.layer_pref(plugin, layer))
            .unwrap_or_default();
        if !pref.on || !m.fields().draws(plugin) {
            return Ok(None);
        }
        let log = |line: &str| m.log_line(line);
        Ok(m.shared.layers.tile(
            plugin,
            layer,
            tile,
            px_per_mm,
            night,
            pref.opacity,
            at_ms,
            &log,
        ))
    }

    /// The colour of each plugin colour id in `mode`: 16 roles (primary,
    /// secondary, muted, good, caution, danger, ramp 0 to 9), RGBA, 4 bytes
    /// each. Night is red on black.
    pub fn plugin_palette(&self, mode: dhruva_core::ColourMode) -> Vec<u8> {
        dhruva_s52::plugin_palette(mode)
            .into_iter()
            .flatten()
            .collect()
    }

    /// The row of a plugin layer under Layers: on or off, and how opaque (0.1
    /// to 1.0). Kept by the engine, over restarts.
    pub fn set_plugin_layer(
        &self,
        plugin: &str,
        layer: &str,
        on: bool,
        opacity: f32,
    ) -> Result<()> {
        if !opacity.is_finite() || !(0.1..=1.0).contains(&opacity) {
            return Err(EngineError::InvalidInput(
                "opacity must be between 0.1 and 1".into(),
            ));
        }
        let m = self.plugin_mgr()?;
        if !m.shared.layers.is_offered(plugin, layer) {
            return Err(EngineError::NotFound);
        }
        self.plugin_store()?
            .set_layer_pref(plugin, layer, super::LayerPref { on, opacity })?;
        self.emit_engine(crate::engine::EngineEvent::Plugins(
            PluginEvent::LayerChanged {
                id: plugin.to_string(),
                layer: layer.to_string(),
            },
        ));
        Ok(())
    }

    /// The chart tile (`render_tile_with_vectors`, which is unchanged) with
    /// the plugin layers that are on painted above it, in `mode`. For
    /// headless use and tests: the app paints plugin lists itself.
    pub fn render_tile_with_plugin_layers(
        &self,
        z: u8,
        x: u32,
        y: u32,
        mode: dhruva_core::ColourMode,
        px_per_mm: f32,
    ) -> Result<Vec<u8>> {
        let png = self.render_tile_with_vectors(z, x, y, mode, px_per_mm)?;
        let night = mode == dhruva_core::ColourMode::Night;
        let bad = |m: String| EngineError::Chart(format!("tile {z}/{x}/{y}: {m}"));
        // Field layers that are on lie under the plugin layers:
        // the same tiles the app is given, painted the way it paints them.
        let mut under: Vec<super::field_render::FieldTile> = Vec::new();
        // Each field's marks, with the neighbour each list is from.
        let mut marks = Vec::new();
        let field_ms = self.field_time_ms();
        for l in self.field_layers().into_iter().filter(|l| l.on) {
            // The wash first, then the marks over it.
            if l.wash
                && let Some(t) = self.field_wash_tile(&l.id, z, x, y, px_per_mm, mode, field_ms)?
            {
                under.push(t);
            }
            if l.marks {
                // A mark and a label are drawn whole by the tile that holds
                // their place, so the neighbours' are painted too: what
                // reaches over the edge is not cut.
                let n = 1i64 << z;
                let around = (-1i64..=1).flat_map(|dx| (-1i64..=1).map(move |dy| (dx, dy)));
                for (dx, dy) in around {
                    let (nx, ny) = ((i64::from(x) + dx).rem_euclid(n), i64::from(y) + dy);
                    if !(0..n).contains(&ny) {
                        continue;
                    }
                    let (nx, ny) = (nx as u32, ny as u32);
                    let t = self.field_marks_tile(&l.id, z, nx, ny, px_per_mm, mode, field_ms)?;
                    if let Some(super::field_render::FieldTile::DrawList(b)) = t {
                        marks.push((b, (dx, dy)));
                    }
                }
            }
        }
        let mut lists = Vec::new();
        let at_ms = self.chart_ms_or(None);
        for l in self.plugin_layers() {
            if let Some(b) =
                self.plugin_layer_tile_mode(&l.plugin, &l.layer, z, x, y, px_per_mm, night, at_ms)?
            {
                lists.push(b);
            }
        }
        if lists.is_empty() && under.is_empty() && marks.is_empty() {
            return Ok(png);
        }
        let mut canvas = tiny_skia::Pixmap::decode_png(&png).map_err(|e| bad(e.to_string()))?;
        let palette = super::field_render::glyphs::palette(mode);
        let paint = |canvas: &mut tiny_skia::Pixmap, bytes: &[u8]| -> Result<()> {
            let list = dhruva_s52::DrawList::decode(bytes).map_err(bad)?;
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dhruva_s52::paint_with_palette(
                    &list,
                    &palette,
                    dhruva_s52::Library::builtin(),
                    mode,
                    px_per_mm,
                    canvas,
                )
            }))
            .map_err(|_| bad("painting a plugin layer failed".into()))
        };
        // Shading is under every line and every label.
        for t in &under {
            if let super::field_render::FieldTile::Png(b) = t {
                let pm = tiny_skia::Pixmap::decode_png(b).map_err(|e| bad(e.to_string()))?;
                if (pm.width(), pm.height()) == (canvas.width(), canvas.height()) {
                    canvas.draw_pixmap(
                        0,
                        0,
                        pm.as_ref(),
                        &tiny_skia::PixmapPaint::default(),
                        tiny_skia::Transform::identity(),
                        None,
                    );
                }
            }
        }
        for (b, from) in &marks {
            let mut list = dhruva_s52::DrawList::decode(b).map_err(bad)?;
            move_from_neighbour(&mut list, *from);
            self.paint_field_marks(&list, mode, px_per_mm, &mut canvas)
                .map_err(bad)?;
        }
        for b in &lists {
            paint(&mut canvas, b)?;
        }
        canvas.encode_png().map_err(|e| bad(e.to_string()))
    }

    /// Paint a field's marks as the app does: the lines, the sprites, then
    /// each text over its outline.
    fn paint_field_marks(
        &self,
        list: &dhruva_s52::DrawList,
        mode: dhruva_core::ColourMode,
        px_per_mm: f32,
        canvas: &mut tiny_skia::Pixmap,
    ) -> std::result::Result<(), String> {
        use super::field_render::glyphs;
        use dhruva_s52::drawlist::DrawItem;

        let palette = glyphs::palette(mode);
        let sizes = self.field_mark_sizes();
        let paint = |canvas: &mut tiny_skia::Pixmap, items: Vec<DrawItem>| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                dhruva_s52::paint_with_palette(
                    &dhruva_s52::DrawList { items },
                    &palette,
                    dhruva_s52::Library::builtin(),
                    mode,
                    px_per_mm,
                    canvas,
                )
            }))
            .map_err(|_| "painting a field's marks failed".to_string())
        };
        let lines = list
            .items
            .iter()
            .filter(|i| matches!(i, DrawItem::Line { .. }))
            .cloned()
            .collect();
        paint(canvas, lines)?;
        let scale = canvas.width() as f32 / 4096.0;
        for item in &list.items {
            if let DrawItem::Symbol {
                id,
                at,
                rotation_deg,
                ..
            } = item
                && let Some(shape) = glyphs::shape(*id, &sizes)
            {
                let at = (at[0] * scale, at[1] * scale);
                glyphs::paint(canvas, &shape, at, *rotation_deg, 1.0, mode);
            }
        }
        let mut texts = Vec::new();
        for item in &list.items {
            let DrawItem::Text {
                offset_px, colour, ..
            } = item
            else {
                continue;
            };
            let o = glyphs::OUTLINE_PX;
            let around = [-o, 0.0, o]
                .into_iter()
                .flat_map(|dx| [-o, 0.0, o].map(|dy| (dx, dy)))
                .filter(|d| *d != (0.0, 0.0));
            let at = (*offset_px, *colour);
            for (dx, dy) in around {
                let mut under = item.clone();
                if let DrawItem::Text {
                    offset_px, colour, ..
                } = &mut under
                {
                    *offset_px = [at.0[0] + dx, at.0[1] + dy];
                    *colour = glyphs::OUTLINE;
                }
                texts.push(under);
            }
            texts.push(item.clone());
        }
        paint(canvas, texts)
    }

    /// Test hook: what is held of a layer.
    #[doc(hidden)]
    pub fn plugin_layer_stats(&self, plugin: &str, layer: &str) -> Option<super::LayerStats> {
        self.plugin_manager()?.shared.layers.stats(plugin, layer)
    }

    /// Test hook: the time one tile may take, in ms.
    #[doc(hidden)]
    pub fn plugin_set_tile_budget_ms(&self, ms: u64) {
        if let Some(m) = self.plugin_manager() {
            m.shared.layers.set_budget_ms(ms);
        }
    }

    /// Test hook: bytes of plugin layer data held (all plugins).
    #[doc(hidden)]
    pub fn plugin_layer_bytes(&self) -> usize {
        self.plugin_manager()
            .map_or(0, |m| m.shared.layers.used_bytes())
    }

    /// Test hook: every feature of a tile takes this many microseconds more.
    #[doc(hidden)]
    pub fn plugin_set_tile_feature_delay_us(&self, us: u64) {
        if let Some(m) = self.plugin_manager() {
            m.shared.layers.set_feature_delay_us(us);
        }
    }

    /// Test hook: S-52 symbols drawn as a dot for want of a known name,
    /// since the engine started.
    #[doc(hidden)]
    pub fn plugin_layer_symbol_fallbacks(&self) -> u64 {
        self.plugin_manager()
            .map_or(0, |m| m.shared.layers.symbol_fallbacks())
    }

    /// Test hook: polygons drawn as an outline only because their fill was
    /// too complex, since the engine started.
    #[doc(hidden)]
    pub fn plugin_layer_fills_skipped(&self) -> u64 {
        self.plugin_manager()
            .map_or(0, |m| m.shared.layers.fills_skipped())
    }

    /// Test hook: what a layer's index is charged and what it really
    /// holds, in bytes (builds the index if it is not built yet).
    #[doc(hidden)]
    pub fn plugin_layer_index_probe(&self, plugin: &str, layer: &str) -> Option<(usize, usize)> {
        self.plugin_manager()?
            .shared
            .layers
            .index_probe(plugin, layer)
    }

    /// Test hook: layer versions held in memory, and indexes made so far.
    #[doc(hidden)]
    pub fn plugin_layer_versions(&self) -> (usize, usize) {
        self.plugin_manager()
            .map_or((0, 0), |m| m.shared.layers.versions())
    }

    /// Test hook: set the engine-side plugin data cap, in bytes.
    #[doc(hidden)]
    pub fn plugin_set_data_cap(&self, bytes: usize) {
        if let Some(m) = self.plugin_manager() {
            m.shared.layers.set_data_cap(bytes);
        }
    }

    pub(super) fn plugin_mgr(&self) -> Result<std::sync::Arc<super::PluginManager>> {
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

    /// Pings the supervisor has sent. Test hook.
    #[doc(hidden)]
    pub fn plugin_pings(&self) -> u64 {
        self.plugin_manager().map_or(0, |p| p.pings())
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

/// Put a neighbouring tile's marks where they are on this one: `(dx, dy)`
/// tiles away. Its lines stop at its own edge, so they are left out.
fn move_from_neighbour(list: &mut dhruva_s52::DrawList, (dx, dy): (i64, i64)) {
    use dhruva_s52::drawlist::DrawItem;
    if (dx, dy) == (0, 0) {
        return;
    }
    let by = [dx as f32 * 4096.0, dy as f32 * 4096.0];
    list.items.retain(|i| !matches!(i, DrawItem::Line { .. }));
    for item in &mut list.items {
        if let DrawItem::Symbol { at, .. } | DrawItem::Text { at, .. } = item {
            *at = [at[0] + by[0], at[1] + by[1]];
        }
    }
}
