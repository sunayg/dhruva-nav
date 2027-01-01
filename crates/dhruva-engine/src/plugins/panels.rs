// SPDX-License-Identifier: GPL-3.0-or-later

//! Panels: the trees of widgets a plugin sends (spec §9.7, plan Task 11).
//!
//! The engine keeps the current tree of each panel and serves it to the app.
//! Everything here is iterative (the tree is untrusted, and `UiNode`'s own
//! `Drop` is iterative for the same reason), and all text is stripped to plain
//! text before it is stored.
//!
//! Limits: 2,000 nodes, 16 levels, 256 KiB encoded. The wire already stops a
//! tree over 2,000 nodes or 16 levels; they are checked again here because
//! `UpdateNode` makes one bigger tree out of two. A tree over a limit is
//! refused as "too deep" or "too big" and the plugin gets a strike; the
//! previous tree stays.
//!
//! Change events to the app are at most ten a second per panel, always with
//! the latest tree (`Panels::set` and `update_node` say whether to tell now;
//! `Panels::due` says when to tell the rest). The outbox that coalesces events
//! *to a plugin* is not used: those are `ToHost` messages for one host; this
//! is a timer on a per-panel flag.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use dhruva_plugin_protocol::{
    Cell, LatLon, MAX_LABEL_CHARS, MAX_PANEL_DEPTH, MAX_PANEL_NODES, MAX_TEXT_FIELD_CHARS,
    UiAction, UiKind, UiNode, tree_depth,
};

use super::lock;
use super::services::strip_text;
use super::validate::MAX_PANEL_BYTES;

/// Two change events of one panel are at least this far apart (10 a second).
pub const EVENT_EVERY: Duration = Duration::from_millis(100);

/// Why a panel change was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelError {
    /// Over 16 levels. The plugin is struck.
    TooDeep,
    /// Over 2,000 nodes or 256 KiB. The plugin is struck.
    TooBig,
    /// `UpdateNode` for an id the panel does not have, or for a panel with no
    /// tree yet. An error, no strike.
    NoSuchNode,
    /// Two nodes of one panel have the same id. An error, no strike.
    DuplicateId,
}

impl PanelError {
    /// The plugin made a panel the engine will not hold.
    pub fn is_strike(&self) -> bool {
        matches!(self, PanelError::TooDeep | PanelError::TooBig)
    }

    pub fn text(&self) -> &'static str {
        match self {
            PanelError::TooDeep => "too deep",
            PanelError::TooBig => "too big",
            PanelError::NoSuchNode => "no such node",
            PanelError::DuplicateId => "two nodes have the same id",
        }
    }
}

/// Coalesces changes into events at least `every` apart, the last one always
/// told. Used for panels, jobs and fields.
#[derive(Default)]
pub(super) struct Gate {
    last: Option<Duration>,
    /// A change since `last` that the app has not been told of.
    dirty: bool,
}

impl Gate {
    fn open(&self, now: Duration, every: Duration) -> bool {
        self.last.is_none_or(|t| now.saturating_sub(t) >= every)
    }

    /// A change that `due` is to tell.
    pub(super) fn mark(&mut self) {
        self.dirty = true;
    }

    /// A change at `now`: true if the app is to be told now. If not, it is
    /// told by `due` when `every` has passed.
    pub(super) fn touch(&mut self, now: Duration, every: Duration) -> bool {
        self.dirty = true;
        self.due(now, every)
    }

    /// Is there a change to tell now? Said once.
    pub(super) fn due(&mut self, now: Duration, every: Duration) -> bool {
        let tell = self.dirty && self.open(now, every);
        if tell {
            self.dirty = false;
            self.last = Some(now);
        }
        tell
    }

    /// When the change that waits may be told.
    pub(super) fn next_due(&self, every: Duration) -> Option<Duration> {
        self.dirty
            .then(|| self.last.map_or(Duration::ZERO, |t| t + every))
    }
}

/// A place that says (hint `chart`) which layer draws it.
pub(super) struct ChartPlace {
    pub plugin: String,
    pub panel: String,
    pub node: String,
    pub layer: String,
    pub label: String,
    pub at: LatLon,
}

/// A list of rows that says (hint `chart`) which layer draws its rows.
pub(super) struct ChartList {
    pub plugin: String,
    pub panel: String,
    pub node: String,
    pub layer: String,
    pub rows: Vec<String>,
}

struct Entry {
    tree: UiNode,
    gate: Gate,
}

#[derive(Default)]
pub struct Panels {
    m: Mutex<BTreeMap<(String, String), Entry>>,
}

fn clean_kind(k: &mut UiKind) {
    let c = |s: &mut String| *s = strip_text(s);
    match k {
        UiKind::Column | UiKind::Row | UiKind::Divider => {}
        UiKind::Section { title } => c(title),
        UiKind::Text { text, .. } => c(text),
        UiKind::Value { label, .. } => c(label),
        UiKind::Facts { rows } => {
            for (a, b) in rows {
                c(a);
                c(b);
            }
        }
        UiKind::Table { columns, rows } => {
            columns.iter_mut().for_each(c);
            rows.iter_mut().flatten().for_each(c);
        }
        UiKind::Chart { series, .. } | UiKind::DataChart { series, .. } => {
            series.iter_mut().for_each(|s| c(&mut s.name))
        }
        UiKind::DataTable { columns, rows } => {
            columns.iter_mut().for_each(c);
            for cell in rows.iter_mut().flatten() {
                if let Cell::Text(t) = cell {
                    c(t);
                }
            }
        }
        UiKind::Area { label, .. } => c(label),
        UiKind::Rows { label, rows, .. } => {
            c(label);
            for row in rows {
                c(&mut row.title);
                for cell in row.detail.iter_mut().chain(&mut row.value) {
                    if let Cell::Text(t) = cell {
                        c(t);
                    }
                }
            }
        }
        UiKind::Progress { text, .. } | UiKind::Status { text, .. } => c(text),
        UiKind::Toggle { label, .. }
        | UiKind::Number { label, .. }
        | UiKind::DateTime { label, .. }
        | UiKind::Button { label, .. } => c(label),
        UiKind::Choice { label, options, .. } => {
            c(label);
            options.iter_mut().for_each(c);
        }
        UiKind::TextField { label, value, .. } => {
            c(label);
            c(value);
        }
        UiKind::File { label, name } | UiKind::Position { label, name, .. } => {
            c(label);
            if let Some(n) = name {
                c(n);
            }
        }
    }
}

/// Strip the text of a whole tree, without recursion.
fn clean_tree(root: &mut UiNode) {
    let mut todo: Vec<&mut UiNode> = vec![root];
    while let Some(n) = todo.pop() {
        clean_kind(&mut n.kind);
        if let Some(why) = &mut n.off {
            *why = strip_text(why);
        }
        for (name, value) in &mut n.hints {
            *name = strip_text(name);
            *value = strip_text(value);
        }
        todo.extend(n.children.iter_mut());
    }
}

/// Every limit of a whole panel.
fn check_tree(root: &UiNode) -> Result<(), PanelError> {
    if tree_depth(root) > MAX_PANEL_DEPTH {
        return Err(PanelError::TooDeep);
    }
    let mut ids: HashSet<&str> = HashSet::new();
    let mut todo = vec![root];
    while let Some(n) = todo.pop() {
        if ids.len() >= MAX_PANEL_NODES {
            return Err(PanelError::TooBig);
        }
        if !ids.insert(n.id.as_str()) {
            return Err(PanelError::DuplicateId);
        }
        todo.extend(n.children.iter());
    }
    match postcard::experimental::serialized_size(root) {
        Ok(n) if n <= MAX_PANEL_BYTES => Ok(()),
        _ => Err(PanelError::TooBig),
    }
}

/// The child indexes from `root` to the node with this id, if there is one.
fn path_to(root: &UiNode, id: &str) -> Option<Vec<usize>> {
    let mut todo: Vec<(&UiNode, Vec<usize>)> = vec![(root, Vec::new())];
    while let Some((n, path)) = todo.pop() {
        if n.id == id {
            return Some(path);
        }
        for (i, c) in n.children.iter().enumerate() {
            let mut p = path.clone();
            p.push(i);
            todo.push((c, p));
        }
    }
    None
}

fn at_path<'a>(root: &'a mut UiNode, path: &[usize]) -> &'a mut UiNode {
    let mut cur = root;
    for i in path {
        cur = &mut cur.children[*i];
    }
    cur
}

impl Panels {
    /// A plugin set the whole tree. True: tell the app now.
    pub fn set(
        &self,
        plugin: &str,
        panel: &str,
        mut tree: UiNode,
        now: Duration,
    ) -> Result<bool, PanelError> {
        clean_tree(&mut tree);
        check_tree(&tree)?;
        let mut g = lock(&self.m);
        let e = g
            .entry((plugin.to_string(), panel.to_string()))
            .or_insert_with(|| Entry {
                tree: UiNode::new("", UiKind::Column, vec![]),
                gate: Gate::default(),
            });
        e.tree = tree;
        Ok(e.gate.touch(now, EVENT_EVERY))
    }

    /// A plugin replaced the node with the id of `node`. True: tell the app
    /// now. The merged panel must pass every limit; if not, nothing changes.
    pub fn update_node(
        &self,
        plugin: &str,
        panel: &str,
        mut node: UiNode,
        now: Duration,
    ) -> Result<bool, PanelError> {
        clean_tree(&mut node);
        let mut g = lock(&self.m);
        let e = g
            .get_mut(&(plugin.to_string(), panel.to_string()))
            .ok_or(PanelError::NoSuchNode)?;
        let path = path_to(&e.tree, &node.id).ok_or(PanelError::NoSuchNode)?;
        let old = std::mem::replace(at_path(&mut e.tree, &path), node);
        if let Err(why) = check_tree(&e.tree) {
            *at_path(&mut e.tree, &path) = old;
            return Err(why);
        }
        Ok(e.gate.touch(now, EVENT_EVERY))
    }

    /// A job reports progress: the `Progress` node of this job in one of the
    /// plugin's panels takes the new fraction and text. `None`: no panel has
    /// one (nothing to do). Otherwise the panel and the result of the
    /// update (true: tell the app now).
    pub fn set_progress(
        &self,
        plugin: &str,
        job: u64,
        fraction: Option<f32>,
        text: &str,
        now: Duration,
    ) -> Option<(String, Result<bool, PanelError>)> {
        let (panel, mut node) = {
            let g = lock(&self.m);
            g.iter()
                .filter(|((p, _), _)| p == plugin)
                .find_map(|((_, panel), e)| {
                    let mut stack = vec![&e.tree];
                    while let Some(n) = stack.pop() {
                        if matches!(n.kind, UiKind::Progress { job: Some(j), .. } if j == job) {
                            let mut new = UiNode::new(
                                n.id.clone(),
                                UiKind::Progress {
                                    job: Some(job),
                                    fraction,
                                    text: String::new(),
                                },
                                vec![],
                            );
                            new.off = n.off.clone();
                            new.hints = n.hints.clone();
                            return Some((panel.clone(), new));
                        }
                        stack.extend(n.children.iter());
                    }
                    None
                })?
        };
        if let UiKind::Progress { text: t, .. } = &mut node.kind {
            *t = text.to_string();
        }
        let r = self.update_node(plugin, &panel, node, now);
        Some((panel, r))
    }

    /// The current tree.
    pub fn get(&self, plugin: &str, panel: &str) -> Option<UiNode> {
        lock(&self.m)
            .get(&(plugin.to_string(), panel.to_string()))
            .map(|e| e.tree.clone())
    }

    /// What the root of this panel's tree says about the chart: that the
    /// plugin's drawing goes with the panel (hint `on-chart` = `while-open`),
    /// and that only its fields are drawn while it is open (`fields` =
    /// `mine`). `None`: there is no tree.
    pub(super) fn root_hints(&self, plugin: &str, panel: &str) -> Option<(bool, bool)> {
        lock(&self.m)
            .get(&(plugin.to_string(), panel.to_string()))
            .map(|e| {
                let has = |name: &str, value: &str| {
                    e.tree.hints.iter().any(|(k, v)| k == name && v == value)
                };
                (has("on-chart", "while-open"), has("fields", "mine"))
            })
    }

    /// The times the root of this panel's tree says it is about (hints
    /// `time-from` and `time-to`, UTC milliseconds). `None`: not both are
    /// numbers from 1970 to 9999, the second after the first.
    pub(super) fn time_span(&self, plugin: &str, panel: &str) -> Option<(i64, i64)> {
        /// The last millisecond of the year 9999.
        const LAST_MS: i64 = 253_402_300_799_999;
        let ms = |name| {
            let v = self.root_hint(plugin, panel, name)?.parse::<i64>().ok()?;
            (0..=LAST_MS).contains(&v).then_some(v)
        };
        let (from, to) = (ms("time-from")?, ms("time-to")?);
        (from < to).then_some((from, to))
    }

    /// The value of a hint on the root of this panel's tree.
    pub(super) fn root_hint(&self, plugin: &str, panel: &str, name: &str) -> Option<String> {
        lock(&self.m)
            .get(&(plugin.to_string(), panel.to_string()))?
            .tree
            .hints
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }

    /// Every list with a `chart` hint that can be picked from: not greyed
    /// out, and in nothing that is.
    pub(super) fn chart_lists(&self) -> Vec<ChartList> {
        let mut out = Vec::new();
        for ((plugin, panel), e) in lock(&self.m).iter() {
            let mut todo = vec![&e.tree];
            while let Some(n) = todo.pop() {
                if n.off.is_some() {
                    continue;
                }
                if let UiKind::Rows { rows, .. } = &n.kind
                    && let Some((_, layer)) = n.hints.iter().find(|(k, _)| k == "chart")
                {
                    out.push(ChartList {
                        plugin: plugin.clone(),
                        panel: panel.clone(),
                        node: n.id.clone(),
                        layer: layer.clone(),
                        rows: rows.iter().map(|r| r.id.clone()).collect(),
                    });
                }
                todo.extend(n.children.iter().rev());
            }
        }
        out
    }

    /// Every place with a `chart` hint and a position that can be changed:
    /// not greyed out, and in nothing that is. By panel, in tree order.
    pub(super) fn chart_places(&self) -> Vec<ChartPlace> {
        let g = lock(&self.m);
        let mut panels: Vec<_> = g.iter().collect();
        panels.sort_by(|a, b| a.0.cmp(b.0));
        let mut out = Vec::new();
        for ((plugin, panel), e) in panels {
            let mut todo = vec![&e.tree];
            while let Some(n) = todo.pop() {
                if n.off.is_some() {
                    continue;
                }
                if let UiKind::Position {
                    label,
                    at: Some(at),
                    ..
                } = &n.kind
                    && let Some((_, layer)) = n.hints.iter().find(|(k, _)| k == "chart")
                {
                    out.push(ChartPlace {
                        plugin: plugin.clone(),
                        panel: panel.clone(),
                        node: n.id.clone(),
                        layer: layer.clone(),
                        label: label.clone(),
                        at: *at,
                    });
                }
                todo.extend(n.children.iter().rev());
            }
        }
        out
    }

    /// Panels with a change the app has not been told of, whose 100 ms are
    /// over. Each is returned once.
    pub fn due(&self, now: Duration) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (k, e) in lock(&self.m).iter_mut() {
            if e.gate.due(now, EVENT_EVERY) {
                out.push(k.clone());
            }
        }
        out
    }

    /// When the next change may be told.
    pub fn next_due(&self) -> Option<Duration> {
        lock(&self.m)
            .values()
            .filter_map(|e| e.gate.next_due(EVENT_EVERY))
            .min()
    }

    /// All of a plugin's panels go (turned off, removed, updated).
    pub fn clear_plugin(&self, plugin: &str) {
        lock(&self.m).retain(|(p, _), _| p != plugin);
    }

    /// Does `action` fit the node `node` of this panel, and may it be done?
    pub fn check_action(
        &self,
        plugin: &str,
        panel: &str,
        node: &str,
        action: &UiAction,
    ) -> Result<(), ActionError> {
        self.check_press(plugin, panel, node, action, None)
            .map(|_| ())
    }

    /// [`Panels::check_action`] for a press the app says was on a button
    /// that saves a route, showing `shown`. Ok(true) only if the node as it
    /// is now is that button: a `Button` with the hint `saves` = `route`
    /// whose label is `shown` and says Save ([`says_save`]). Both are
    /// looked at under one lock: a plugin may change its tree at any time.
    pub fn check_press(
        &self,
        plugin: &str,
        panel: &str,
        node: &str,
        action: &UiAction,
        shown: Option<&str>,
    ) -> Result<bool, ActionError> {
        let g = lock(&self.m);
        let e = g
            .get(&(plugin.to_string(), panel.to_string()))
            .ok_or(ActionError::NoPanel)?;
        let path = path_to(&e.tree, node).ok_or(ActionError::NoNode)?;
        // A node is off when it, or anything it is in, is off.
        let mut n = &e.tree;
        let mut off = n.off.is_some();
        for i in &path {
            n = &n.children[*i];
            off |= n.off.is_some();
        }
        if off {
            return Err(ActionError::Off);
        }
        // A row that went while the person was tapping it is dropped, as a
        // greyed control is.
        if let (UiKind::Rows { rows, .. }, UiAction::PickRow(id)) = (&n.kind, action) {
            return match rows.iter().any(|r| r.id == *id) {
                true => Ok(false),
                false => Err(ActionError::Off),
            };
        }
        action_fits(&n.kind, action).map_err(ActionError::Misfit)?;
        Ok(match (&n.kind, action, shown) {
            (UiKind::Button { label, .. }, UiAction::Press, Some(shown)) => {
                label == shown
                    && says_save(label)
                    && n.hints.iter().any(|(k, v)| k == "saves" && v == "route")
            }
            _ => false,
        })
    }
}

/// A label whose first word is "Save", exactly: what a person reads before
/// a press that saves without asking again.
fn says_save(label: &str) -> bool {
    label == "Save" || label.starts_with("Save ")
}

/// Why `plugin_ui` refused an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionError {
    NoPanel,
    NoNode,
    /// The node is greyed out: the action is dropped, and it is not an error
    /// (the tap and the panel crossed on the way).
    Off,
    Misfit(&'static str),
}

fn latlon_ok(p: &LatLon) -> bool {
    p.lat_deg.is_finite()
        && p.lon_deg.is_finite()
        && p.lat_deg.abs() <= 90.0
        && p.lon_deg.abs() <= 180.0
}

/// What a person may do to each widget. A button is pressed; a file node is
/// pressed to pick (the plugin then asks with `PickFile`).
fn action_fits(kind: &UiKind, action: &UiAction) -> Result<(), &'static str> {
    match (kind, action) {
        (
            UiKind::Button { .. } | UiKind::File { .. } | UiKind::Progress { .. },
            UiAction::Press,
        ) => Ok(()),
        (UiKind::Toggle { .. }, UiAction::SetBool(_)) => Ok(()),
        (UiKind::Choice { options, .. }, UiAction::SetChoice(i)) => {
            if (*i as usize) < options.len() {
                Ok(())
            } else {
                Err("that choice is not in the list")
            }
        }
        (UiKind::Number { min, max, .. }, UiAction::SetNumber(v)) => {
            if v.is_finite() && *v >= *min && *v <= *max {
                Ok(())
            } else {
                Err("that number is out of range")
            }
        }
        (UiKind::TextField { max_len, .. }, UiAction::SetText(s)) => {
            let limit = (*max_len as usize).min(MAX_TEXT_FIELD_CHARS);
            if s.chars().count() <= limit {
                Ok(())
            } else {
                Err("that text is too long")
            }
        }
        (UiKind::DateTime { .. }, UiAction::SetDateTime(_)) => Ok(()),
        (UiKind::Position { .. }, UiAction::SetPosition(p)) => {
            if !latlon_ok(&p.at) {
                Err("that position is off the globe")
            } else if p
                .name
                .as_ref()
                .is_some_and(|n| n.chars().count() > MAX_LABEL_CHARS)
            {
                Err("that name is too long")
            } else {
                Ok(())
            }
        }
        (UiKind::Area { .. }, UiAction::SetArea(b)) => {
            if super::validate::geo_box(b, "area").is_ok() {
                Ok(())
            } else {
                Err("that box is off the globe")
            }
        }
        _ => Err("that does not fit this widget"),
    }
}
