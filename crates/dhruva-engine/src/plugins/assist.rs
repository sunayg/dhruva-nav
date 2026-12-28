// SPDX-License-Identifier: GPL-3.0-or-later

//! Runs of a plugin's tool for an AI app (AI part 4): what the engine's
//! callers see, the list of tools and runs, and what a run may ask for.
//! The supervisor starts, watches and ends them (`supervisor/assist.rs`).
//!
//! Nothing here takes `core`, so no alarm, MOB or route following ever
//! waits for a run.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use dhruva_plugin_protocol::{Request, StorageOp};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub use dhruva_plugin_protocol::AssistTool;

use super::supervisor::Cmd;
use super::{PluginManager, PluginState, Shared, lock};
use crate::engine::Engine;

/// A run that is a job is told to stop after this long.
pub(crate) const RUN_LIMIT: Duration = Duration::from_secs(300);
/// How long the result of an ended run is kept.
const KEPT_FOR: Duration = Duration::from_secs(600);
/// Most ended runs kept (their answers are up to 48 KiB each), in all and
/// for one app: one app can't push out the others' results.
const KEPT_MAX: usize = 64;
const KEPT_PER_APP: usize = 8;
/// A plugin that broke this often on an AI's question is closed to AI apps.
const BROKEN_MAX: u8 = 2;
/// How long a caller waits for the supervisor to take its request.
const TAKEN_WITHIN: Duration = Duration::from_secs(5);
/// Most forecasts [`Engine::forecasts_on_hand`] lists.
const FORECASTS_MAX: usize = 10;

/// A running plugin with tools for AI apps.
#[derive(Debug, Clone, PartialEq)]
pub struct AssistPlugin {
    pub id: String,
    pub name: String,
    /// The hash of the signing key, as hex; `None` when unsigned.
    pub key: Option<String>,
    /// It was ever granted Position (it may remember what it read).
    pub needs_position: bool,
    /// The same for Routes.
    pub needs_routes: bool,
    /// It may use the internet (in Dhruva, also when this is a copy).
    pub network: bool,
    /// It broke twice on an AI's question: no AI may use it until Dhruva
    /// restarts.
    pub blocked: bool,
    pub tools: Vec<AssistTool>,
}

/// Why a run or a question was not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssistRefused {
    NoSuchTool,
    NotRunning,
    Busy,
    Blocked,
    /// The tool uses the network: a person says yes first.
    NeedsYes,
    /// "Plugins may use the internet" is off.
    InternetOff,
    /// Why, in the engine's words.
    Bad(String),
    /// The plugin's own refusal, in its words.
    Plugin(String),
    /// A person came to use the plugin.
    Person,
    /// The plugin did not answer in time.
    TooLate,
    /// The plugin stopped.
    Stopped,
    /// The plugin, or its host, broke on this question.
    Broke,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AssistState {
    /// `text` is the plugin's latest progress line (may be empty).
    Running {
        text: String,
    },
    Done(serde_json::Value),
    Failed(String),
    /// Unknown, another app's, cancelled, or too old.
    Gone,
}

/// A saved forecast a plugin may have used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunForecast {
    /// The plugin's own words.
    pub source: String,
    pub run_time_ms: i64,
    pub last_valid_ms: i64,
}

/// What a caller asks of the supervisor.
pub(crate) enum Ask {
    Start {
        app: Uuid,
        plugin: String,
        tool: String,
        args: String,
        reply: Sender<Result<u64, AssistRefused>>,
    },
    Question {
        plugin: String,
        tool: String,
        args: String,
        until: Instant,
        reply: Sender<Result<String, AssistRefused>>,
    },
    Approved {
        plugin: String,
        tool: String,
        args: String,
        reply: Sender<Result<(), AssistRefused>>,
    },
}

struct Run {
    app: Uuid,
    state: AssistState,
    /// Plugin time.
    ended_at: Option<Duration>,
}

/// The tools of the running plugins and the runs, under one short lock in
/// [`Shared`].
#[derive(Default)]
pub(crate) struct Book {
    pub tools: BTreeMap<String, Vec<AssistTool>>,
    /// How often each plugin broke on an AI's question (until restart).
    broken: BTreeMap<String, u8>,
    runs: BTreeMap<u64, Run>,
}

impl Book {
    pub fn blocked(&self, plugin: &str) -> bool {
        self.broken.get(plugin).is_some_and(|n| *n >= BROKEN_MAX)
    }

    pub fn broke(&mut self, plugin: &str) {
        let n = self.broken.entry(plugin.to_string()).or_default();
        *n = n.saturating_add(1);
    }

    pub fn started(&mut self, run: u64, app: Uuid) {
        let state = AssistState::Running {
            text: String::new(),
        };
        let ended_at = None;
        self.runs.insert(
            run,
            Run {
                app,
                state,
                ended_at,
            },
        );
    }

    pub fn forget(&mut self, run: u64) {
        self.runs.remove(&run);
    }

    /// Still wanted by its app.
    pub fn has(&self, run: u64) -> bool {
        self.runs.contains_key(&run)
    }

    pub fn progress(&mut self, run: u64, line: String) {
        if let Some(r) = self.runs.get_mut(&run)
            && let AssistState::Running { text } = &mut r.state
        {
            *text = line;
        }
    }

    pub fn ended(&mut self, run: u64, state: AssistState, now: Duration) {
        if let Some(r) = self.runs.get_mut(&run) {
            r.state = state;
            r.ended_at = Some(now);
        }
        self.prune(now);
    }

    pub fn prune(&mut self, now: Duration) {
        self.runs
            .retain(|_, r| r.ended_at.is_none_or(|t| now.saturating_sub(t) < KEPT_FOR));
        // Newest first.
        let ended: BTreeSet<Reverse<(Duration, u64, Uuid)>> = self
            .runs
            .iter()
            .filter_map(|(n, r)| Some(Reverse((r.ended_at?, *n, r.app))))
            .collect();
        let mut of_app: BTreeMap<Uuid, usize> = BTreeMap::new();
        let mut kept = 0;
        for Reverse((_, n, app)) in ended {
            let mine = of_app.entry(app).or_default();
            if *mine < KEPT_PER_APP && kept < KEPT_MAX {
                *mine += 1;
                kept += 1;
            } else {
                self.runs.remove(&n);
            }
        }
    }

    fn state(&mut self, app: Uuid, run: u64, now: Duration) -> AssistState {
        self.prune(now);
        match self.runs.get(&run) {
            Some(r) if r.app == app => r.state.clone(),
            _ => AssistState::Gone,
        }
    }
}

/// What a run may ask of the engine. A run without a person's yes only
/// reads, logs and reports progress (an allow-list, so a new kind of request
/// starts refused). An approved one has the plugin's own permissions, but
/// can't propose or open the file picker. A saved track shows where the boat
/// has been: without a yes it is for a plugin that was ever granted Position
/// (`had_position`).
pub(crate) fn allowed(approved: bool, had_position: bool, request: &Request) -> bool {
    if approved {
        return !matches!(request, Request::Propose(_) | Request::PickFile { .. });
    }
    if matches!(
        request,
        Request::ReadTracks { .. } | Request::ReadTrack { .. }
    ) {
        return had_position;
    }
    matches!(
        request,
        Request::Log(_)
            | Request::Progress { .. }
            | Request::ReadFix
            | Request::ReadVariation(_)
            | Request::ReadRoutes
            | Request::ReadRoute(_)
            | Request::ReadMarksInBox { .. }
            | Request::ReadMark(_)
            | Request::ReadActive { .. }
            | Request::PickedRead { .. }
            | Request::PickedClose { .. }
            | Request::Storage(StorageOp::Read { .. } | StorageOp::Size { .. } | StorageOp::List)
            | Request::ChartCheck { .. }
            | Request::ChartMask { .. }
            | Request::ChartSafetyDepth
            | Request::FieldsList
            | Request::FieldsRead { .. }
            | Request::FieldsSample { .. }
    )
}

impl PluginManager {
    /// Hand a request to the supervisor and wait for its answer until
    /// `wait` is over.
    fn assist<T>(
        &self,
        wait: Duration,
        ask: impl FnOnce(Sender<Result<T, AssistRefused>>) -> Ask,
    ) -> Result<T, AssistRefused> {
        let (tx, rx): (_, Receiver<Result<T, AssistRefused>>) = channel();
        if !self.shared.inbox.push_ctl(Cmd::Assist(ask(tx))) {
            return Err(AssistRefused::Busy);
        }
        rx.recv_timeout(wait).unwrap_or(Err(AssistRefused::Busy))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn plugin(shared: &Shared, id: String, tools: Vec<AssistTool>) -> Option<AssistPlugin> {
    let row = shared.store.as_ref()?.get(&id).ok()??;
    let ever = shared.store.as_ref()?.ever_granted(&id).ok()?;
    Some(AssistPlugin {
        name: shared.plugin_name(&id),
        key: row.key.map(|k| hex(&Sha256::digest(k))),
        needs_position: ever.position,
        needs_routes: ever.routes,
        network: shared.store.as_ref()?.has_network(&id).ok()?,
        blocked: lock(&shared.assist).blocked(&id),
        tools,
        id,
    })
}

impl Engine {
    /// The running plugins that offer tools to AI apps.
    pub fn assist_plugins(&self) -> Vec<AssistPlugin> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let tools = lock(&m.shared.assist).tools.clone();
        let running: BTreeSet<String> = lock(&m.shared.states)
            .iter()
            .filter(|(_, s)| **s == PluginState::Running)
            .map(|(id, _)| id.clone())
            .collect();
        tools
            .into_iter()
            .filter(|(id, _)| running.contains(id))
            .filter_map(|(id, t)| plugin(&m.shared, id, t))
            .collect()
    }

    /// Whether the installed plugin was ever granted Position, and Routes,
    /// running or not.
    pub fn plugin_ever_granted(&self, id: &str) -> (bool, bool) {
        let store = self.plugin_manager().and_then(|m| m.store().cloned());
        let ever = store.and_then(|s| s.ever_granted(id).ok());
        ever.map_or((false, false), |e| (e.position, e.routes))
    }

    /// The line a person is asked about a `uses-network` tool
    /// (`ask-person`). Waits for the plugin until `until`.
    pub fn assist_ask(
        &self,
        plugin: &str,
        tool: &str,
        args: &str,
        until: Instant,
    ) -> Result<String, AssistRefused> {
        let m = self.plugin_manager().ok_or(AssistRefused::NotRunning)?;
        let wait = until.saturating_duration_since(Instant::now());
        m.assist(wait, |reply| Ask::Question {
            plugin: plugin.to_string(),
            tool: tool.to_string(),
            args: args.to_string(),
            until,
            reply,
        })
    }

    /// Start a tool that does not use the network, for the AI app `app`.
    /// Answers at once with the run's number.
    pub fn assist_start(
        &self,
        app: Uuid,
        plugin: &str,
        tool: &str,
        args: &str,
    ) -> Result<u64, AssistRefused> {
        let m = self.plugin_manager().ok_or(AssistRefused::NotRunning)?;
        m.assist(TAKEN_WITHIN, |reply| Ask::Start {
            app,
            plugin: plugin.to_string(),
            tool: tool.to_string(),
            args: args.to_string(),
            reply,
        })
    }

    /// How a run stands. Another app's run is [`AssistState::Gone`].
    pub fn assist_state(&self, app: Uuid, run: u64) -> AssistState {
        self.plugin_manager().map_or(AssistState::Gone, |m| {
            let now = m.shared.time.now();
            lock(&m.shared.assist).state(app, run, now)
        })
    }

    /// Forget every run of this app; one that is going is told to stop.
    pub fn assist_cancel(&self, app: Uuid) {
        if let Some(m) = self.plugin_manager() {
            lock(&m.shared.assist).runs.retain(|_, r| r.app != app);
            m.shared.inbox.wake();
        }
    }

    /// Forget this run of the app; if it is going it is told to stop.
    pub fn assist_cancel_run(&self, app: Uuid, run: u64) {
        if let Some(m) = self.plugin_manager() {
            lock(&m.shared.assist)
                .runs
                .retain(|n, r| *n != run || r.app != app);
            m.shared.inbox.wake();
        }
    }

    /// Run a `uses-network` tool after the person's yes, as a job of their
    /// own (it has a chip and Cancel). Its answer is not kept.
    pub fn assist_approved(
        &self,
        plugin: &str,
        tool: &str,
        args: &str,
    ) -> Result<(), AssistRefused> {
        let m = self.plugin_manager().ok_or(AssistRefused::NotRunning)?;
        m.assist(TAKEN_WITHIN, |reply| Ask::Approved {
            plugin: plugin.to_string(),
            tool: tool.to_string(),
            args: args.to_string(),
            reply,
        })
    }

    /// The saved forecasts, newest run first, 10 at most.
    pub fn forecasts_on_hand(&self) -> Vec<RunForecast> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let mut runs: BTreeMap<(i64, String), i64> = BTreeMap::new();
        for (f, _) in m.shared.fields.list_with_generation() {
            let Some(last) = f.meta.valid_times_ms.iter().copied().max() else {
                continue;
            };
            let at = runs
                .entry((f.meta.run_time_ms, f.meta.source))
                .or_insert(last);
            *at = (*at).max(last);
        }
        runs.into_iter()
            .rev()
            .take(FORECASTS_MAX)
            .map(|((run_time_ms, source), last_valid_ms)| RunForecast {
                source,
                run_time_ms,
                last_valid_ms,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_results_are_kept_for_an_app_and_64_in_all() {
        let mut book = Book::default();
        let now = Duration::from_secs(1);
        let apps: Vec<Uuid> = (1..=9).map(Uuid::from_u128).collect();
        let mut run = 0;
        for app in &apps {
            for _ in 0..10 {
                run += 1;
                book.started(run, *app);
                book.ended(run, AssistState::Failed("x".into()), now);
            }
        }
        let of = |book: &Book, app: Uuid| {
            let v = book.runs.iter().filter(|(_, r)| r.app == app);
            v.map(|(n, _)| *n).collect::<Vec<_>>()
        };
        assert_eq!(book.runs.len(), 64);
        // The newest of each app stay; the oldest app of all has none left.
        assert_eq!(of(&book, apps[8]), (83..=90).collect::<Vec<_>>());
        assert_eq!(of(&book, apps[1]), (13..=20).collect::<Vec<_>>());
        assert!(of(&book, apps[0]).is_empty());
        // A run that goes is not a kept result.
        book.started(100, apps[8]);
        book.prune(now);
        assert_eq!(of(&book, apps[8]).len(), 9);
    }
}
