// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin tools an AI app may use while Dhruva is open. Whether it may
//! use a plugin is read again, facts and list both, before every answer and
//! every queued draft. No call here waits for a run.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use dhruva_ai_tools::drafts_box::{DraftBox, DraftState, Proposal};
use dhruva_ai_tools::gate::AppGrant;
use dhruva_ai_tools::live::words::{
    MAX_PLUGIN_LIST_BYTES, NEEDS_YES, NO_SUCH_RUN, NO_SUCH_TOOL, NOT_SWITCHED_ON, PLUGIN_BROKEN,
    PLUGIN_BUSY, PLUGIN_NOT_RUNNING, PLUGIN_REFUSED,
};
use dhruva_ai_tools::live::{ForecastNow, No, PluginNow, PluginsNow, RunNow, Told, ToolNow};
use dhruva_engine::Engine;
use dhruva_engine::plugins::assist::{AssistPlugin, AssistRefused, AssistState};
use dhruva_plugin_protocol::Permission;
use uuid::Uuid;

use super::{LiveDesk, end, lock};

/// Runs remembered; the engine keeps fewer results.
const RUNS_KEPT: usize = 64;
/// What the socket's caller still needs after the plugin has answered.
const ANSWER_MARGIN: Duration = Duration::from_secs(1);
/// Said for a run that failed while its plugin is not running.
const STOPPED: &str = "The plugin stopped or broke.";

/// The runs apps started: which app, and with which plugin.
pub(super) type Runs = BTreeMap<u64, (Uuid, String)>;

/// Whether an app may use a plugin now.
pub(crate) enum May {
    Yes(AssistPlugin),
    /// Switched on for it, but the plugin is not running: nothing to check
    /// it against.
    NotRunning,
    No,
}

/// `facts`: the running plugins, just read.
fn switched(app: &AppGrant, id: &str, facts: &[AssistPlugin]) -> May {
    match facts.iter().find(|p| p.id == id) {
        Some(p) if app.may_use(&p.id, p.key.as_deref(), p.needs_position, p.needs_routes) => {
            May::Yes(p.clone())
        }
        Some(_) => May::No,
        None if app.plugins.iter().any(|p| p.id == id) => May::NotRunning,
        None => May::No,
    }
}

fn refused(why: &str) -> No {
    No::Refused(why.to_string())
}

fn not_run(why: AssistRefused) -> No {
    match why {
        AssistRefused::NoSuchTool => refused(NO_SUCH_TOOL),
        AssistRefused::NotRunning => refused(PLUGIN_NOT_RUNNING),
        AssistRefused::Busy => refused(PLUGIN_BUSY),
        AssistRefused::Blocked => refused(PLUGIN_BROKEN),
        AssistRefused::NeedsYes => refused(NEEDS_YES),
        // A network tool is never run here.
        AssistRefused::InternetOff => refused(PLUGIN_REFUSED),
        AssistRefused::Bad(why) => No::Plugin(why),
    }
}

/// The running plugin, if `app` may use it now.
fn usable(may: May) -> Result<AssistPlugin, No> {
    match may {
        May::Yes(p) => Ok(p),
        May::NotRunning => Err(refused(PLUGIN_NOT_RUNNING)),
        May::No => Err(refused(NOT_SWITCHED_ON)),
    }
}

impl LiveDesk {
    /// The running plugins with tools for AI apps.
    pub(crate) fn assist_facts(&self) -> Vec<AssistPlugin> {
        self.engine
            .upgrade()
            .map_or_else(Vec::new, |e| e.assist_plugins())
    }

    /// The installed plugin's name, and whether it may use the internet,
    /// running or not.
    pub(crate) fn installed(&self, id: &str) -> Option<(String, bool)> {
        let plugins = self.engine.upgrade()?.plugins();
        let p = plugins.into_iter().find(|p| p.id == id)?;
        let network = p
            .permissions
            .iter()
            .any(|(permission, _, granted)| *permission == Permission::Network && *granted);
        Some((p.name, network))
    }

    /// The app as the list has it now.
    fn grant(&self, app: Uuid) -> Option<AppGrant> {
        self.apps().into_iter().flatten().find(|a| a.id == app)
    }

    /// Whether `app` may use the plugin `id`: the facts and the list are read
    /// again.
    pub(crate) fn may_use_now(&self, app: Uuid, id: &str) -> May {
        let facts = self.assist_facts();
        match self.grant(app) {
            Some(app) => switched(&app, id, &facts),
            None => May::No,
        }
    }

    pub(super) fn plugin_list(&self, app: Uuid) -> Result<Told, No> {
        let facts = self.assist_facts();
        let app = self.grant(app).ok_or(No::NotAllowed)?;
        let mut list = PluginsNow {
            plugins: Vec::new(),
            left_out: Vec::new(),
        };
        let mut bytes = 0;
        for p in &facts {
            if p.blocked || !matches!(switched(&app, &p.id, &facts), May::Yes(_)) {
                continue;
            }
            let plugin = PluginNow {
                id: p.id.clone(),
                name: p.name.clone(),
                tools: p
                    .tools
                    .iter()
                    .map(|t| ToolNow {
                        name: t.name.clone(),
                        description: t.description.clone(),
                        needs_yes: t.uses_network,
                        input_schema: None,
                    })
                    .collect(),
            };
            let size = serde_json::to_vec(&plugin).map_err(|_| No::Failed)?.len();
            if bytes + size > MAX_PLUGIN_LIST_BYTES {
                list.left_out.push(plugin.name);
            } else {
                bytes += size;
                list.plugins.push(plugin);
            }
        }
        Ok(Told::Plugins(list))
    }

    pub(super) fn plugin_tool(&self, app: Uuid, plugin: &str, tool: &str) -> Result<Told, No> {
        let p = usable(self.may_use_now(app, plugin))?;
        if p.blocked {
            return Err(refused(PLUGIN_BROKEN));
        }
        let tool = p.tools.iter().find(|t| t.name == tool);
        let tool = tool.ok_or_else(|| refused(NO_SUCH_TOOL))?;
        Ok(Told::PluginTool(ToolNow {
            name: tool.name.clone(),
            description: tool.description.clone(),
            needs_yes: tool.uses_network,
            input_schema: serde_json::from_str(&tool.input_schema).ok(),
        }))
    }

    pub(super) fn plugin_run(
        &self,
        app: Uuid,
        plugin: &str,
        tool: &str,
        args: &serde_json::Value,
    ) -> Result<Told, No> {
        usable(self.may_use_now(app, plugin))?;
        let engine = self.engine.upgrade().ok_or(No::Failed)?;
        let run = engine
            .assist_start(app, plugin, tool, &args.to_string())
            .map_err(not_run)?;
        // Taken away while the run was being started.
        if let Err(no) = usable(self.may_use_now(app, plugin)) {
            self.cancel_runs(&engine, app);
            return Err(no);
        }
        let mut runs = lock(&self.runs);
        if runs.len() >= RUNS_KEPT {
            runs.pop_first();
        }
        runs.insert(run, (app, plugin.to_string()));
        Ok(Told::Run(RunNow {
            run,
            running: true,
            text: String::new(),
            answer: None,
            failed: None,
            forecasts: Vec::new(),
        }))
    }

    pub(super) fn plugin_result(&self, app: Uuid, run: u64) -> Result<Told, No> {
        let plugin = match lock(&self.runs).get(&run) {
            Some((of, plugin)) if *of == app => plugin.clone(),
            _ => return Err(refused(NO_SUCH_RUN)),
        };
        let engine = self.engine.upgrade().ok_or(No::Failed)?;
        let state = engine.assist_state(app, run);
        let forecasts = engine.forecasts_on_hand();
        // After reading, so that nothing read is told once it is taken away.
        let running = match self.may_use_now(app, &plugin) {
            May::Yes(_) => true,
            May::NotRunning => false,
            May::No => {
                self.cancel_runs(&engine, app);
                return Err(refused(NOT_SWITCHED_ON));
            }
        };
        let mut now = RunNow {
            run,
            running: false,
            text: String::new(),
            answer: None,
            failed: None,
            forecasts: Vec::new(),
        };
        // A plugin that is not running can't be checked: none of its words
        // are told.
        match state {
            AssistState::Running { text } => {
                now.running = true;
                if running {
                    now.text = text;
                }
            }
            AssistState::Done(answer) if running => {
                now.answer = Some(answer);
                now.forecasts = forecasts
                    .into_iter()
                    .map(|f| ForecastNow {
                        source: f.source,
                        run_ms: f.run_time_ms,
                        last_valid_ms: f.last_valid_ms,
                    })
                    .collect();
            }
            AssistState::Done(_) => return Err(refused(PLUGIN_NOT_RUNNING)),
            AssistState::Failed(why) => {
                now.failed = Some(if running { why } else { STOPPED.to_string() });
            }
            AssistState::Gone => {
                lock(&self.runs).remove(&run);
                return Err(refused(NO_SUCH_RUN));
            }
        }
        Ok(Told::Run(now))
    }

    fn cancel_runs(&self, engine: &Engine, app: Uuid) {
        engine.assist_cancel(app);
        lock(&self.runs).retain(|_, (of, _)| *of != app);
    }

    /// Cancel the runs the list no longer allows. `apps`: the let-in apps, or
    /// `None` when the list can't be read, which allows nothing.
    pub(super) fn settle_runs(
        &self,
        engine: &Engine,
        apps: Option<&[AppGrant]>,
        facts: &[AssistPlugin],
    ) {
        let runs: Vec<(Uuid, String)> = lock(&self.runs).values().cloned().collect();
        for (app, plugin) in runs {
            let grant = apps.into_iter().flatten().find(|a| a.id == app);
            if grant.is_none_or(|a| matches!(switched(a, &plugin, facts), May::No)) {
                self.cancel_runs(engine, app);
            }
        }
    }

    /// Whether a queued download draft of `app` may stay.
    pub(super) fn keeps_download(
        app: &AppGrant,
        plugin: Option<&str>,
        facts: &[AssistPlugin],
    ) -> bool {
        plugin.is_some_and(|id| !matches!(switched(app, id, facts), May::No))
    }

    /// The line a download draft asks the person with, from its plugin. Asked
    /// before the drafts' lock is taken, as a plugin may be slow. `None` for
    /// anything but a fresh download file.
    pub(super) fn ask_the_plugin(
        &self,
        app: &AppGrant,
        id: Uuid,
        until: Instant,
    ) -> Result<Option<String>, No> {
        let engine = self.engine.upgrade().ok_or(No::Failed)?;
        if engine.draft(id).is_some() || lock(&self.book).ended.contains(&(app.id, id)) {
            return Ok(None);
        }
        let own = self.own_dir.as_deref().ok_or(No::Failed)?;
        let files = DraftBox::at(own, app.id);
        if files.cant_tell(id).is_some() {
            return Ok(None);
        }
        let Ok(waiting) = files.read(id, &app.key_sha256, Utc::now()) else {
            return Ok(None);
        };
        let Proposal::PluginRun { plugin, tool, args } = waiting.proposal else {
            return Ok(None);
        };
        usable(self.may_use_now(app.id, &plugin))?;
        let until = until.checked_sub(ANSWER_MARGIN).unwrap_or(until);
        match engine.assist_ask(&plugin, &tool, &args.to_string(), until) {
            Ok(line) => Ok(Some(line)),
            // Its arguments will not get better.
            Err(AssistRefused::Bad(why)) => {
                let mut book = lock(&self.book);
                end(
                    &mut book,
                    &files,
                    app,
                    id,
                    DraftState::Refused,
                    PLUGIN_REFUSED,
                );
                Err(No::Plugin(why))
            }
            Err(why) => Err(not_run(why)),
        }
    }

    /// Why a download draft of `app` can't be queued, if it can't.
    pub(super) fn may_queue(&self, app: Uuid, plugin: &str) -> Result<(), No> {
        usable(self.may_use_now(app, plugin)).map(|_| ())
    }
}
