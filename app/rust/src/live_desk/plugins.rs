// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin tools an AI app may use while Dhruva is open. Whether it may
//! use a plugin is read again, facts and list both, before every answer and
//! every queued draft. No call here waits for a run.

use std::time::{Duration, Instant};

use chrono::Utc;
use dhruva_ai_tools::drafts_box::{DraftBox, DraftState, Proposal};
pub(crate) use dhruva_ai_tools::engine_side::May;
pub(super) use dhruva_ai_tools::engine_side::Runs;
use dhruva_ai_tools::engine_side::{
    self, not_run, plugin_one, remember_run, run_now, started, switched, take_runs, usable,
};
use dhruva_ai_tools::gate::AppGrant;
use dhruva_ai_tools::live::words::{NO_SUCH_RUN, NOT_SWITCHED_ON, PLUGIN_REFUSED};
use dhruva_ai_tools::live::{No, Told};
use dhruva_engine::Engine;
use dhruva_engine::plugins::assist::{AssistPlugin, AssistRefused, AssistState};
use dhruva_plugin_protocol::Permission;
use uuid::Uuid;

use super::{LiveDesk, end, lock};

/// What the socket's caller still needs after the plugin has answered.
const ANSWER_MARGIN: Duration = Duration::from_secs(1);

/// What a plugin was asked about, and the line it gave.
pub(super) struct Asked {
    pub(super) proposal: Proposal,
    pub(super) line: String,
}

fn refused(why: &str) -> No {
    No::Refused(why.to_string())
}

impl LiveDesk {
    /// The running plugins with tools for AI apps.
    pub(crate) fn assist_facts(&self) -> Vec<AssistPlugin> {
        self.engine
            .upgrade()
            .map_or_else(Vec::new, |e| e.assist_plugins())
    }

    /// The installed plugin's name, whether it may use the internet, and
    /// whether it was ever granted Position and Routes, running or not.
    pub(crate) fn installed(&self, id: &str) -> Option<(String, bool, (bool, bool))> {
        let engine = self.engine.upgrade()?;
        let plugins = engine.plugins();
        let p = plugins.into_iter().find(|p| p.id == id)?;
        let network = p
            .permissions
            .iter()
            .any(|(permission, _, granted)| *permission == Permission::Network && *granted);
        Some((p.name, network, engine.plugin_ever_granted(id)))
    }

    /// The engine's own number of the run an app knows as `run`.
    #[cfg(test)]
    pub(crate) fn engine_run(&self, run: u64) -> u64 {
        run - self.run_base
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
            None => May::No(NOT_SWITCHED_ON),
        }
    }

    pub(super) fn plugin_list(&self, app: Uuid) -> Result<Told, No> {
        let facts = self.assist_facts();
        let app = self.grant(app).ok_or(No::NotAllowed)?;
        engine_side::plugin_list(&app, &facts).map(Told::Plugins)
    }

    pub(super) fn plugin_one(&self, app: Uuid, plugin: &str) -> Result<Told, No> {
        let p = usable(self.may_use_now(app, plugin))?;
        plugin_one(&p).map(Told::PluginOne)
    }

    pub(super) fn plugin_tool(&self, app: Uuid, plugin: &str, tool: &str) -> Result<Told, No> {
        let p = usable(self.may_use_now(app, plugin))?;
        engine_side::tool_now(&p, tool).map(Told::PluginTool)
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
            engine.assist_cancel_run(app, run);
            self.cancel_runs(&engine, app, plugin);
            return Err(no);
        }
        let told = self.run_base + run;
        remember_run(&mut lock(&self.runs), told, app, plugin);
        Ok(Told::Run(started(told)))
    }

    pub(super) fn plugin_result(&self, app: Uuid, run: u64) -> Result<Told, No> {
        let plugin = match lock(&self.runs).get(&run) {
            Some((of, plugin)) if *of == app => plugin.clone(),
            _ => return Err(refused(NO_SUCH_RUN)),
        };
        let engine = self.engine.upgrade().ok_or(No::Failed)?;
        let state = engine.assist_state(app, run - self.run_base);
        let forecasts = engine.forecasts_on_hand();
        // After reading, so that nothing read is told once it is taken away.
        let running = match self.may_use_now(app, &plugin) {
            May::Yes(_) => true,
            May::NotRunning => false,
            May::No(_) => {
                self.cancel_runs(&engine, app, &plugin);
                return Err(refused(NOT_SWITCHED_ON));
            }
        };
        if matches!(state, AssistState::Gone) {
            lock(&self.runs).remove(&run);
        }
        run_now(run, state, forecasts, running).map(Told::Run)
    }

    /// Cancel the app's runs with this plugin, and no others.
    fn cancel_runs(&self, engine: &Engine, app: Uuid, plugin: &str) {
        for run in take_runs(&mut lock(&self.runs), app, plugin) {
            engine.assist_cancel_run(app, run - self.run_base);
        }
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
            match grant {
                // Gone from the list: all of it goes.
                None => {
                    engine.assist_cancel(app);
                    lock(&self.runs).retain(|_, (of, _)| *of != app);
                }
                Some(a) if matches!(switched(a, &plugin, facts), May::No(_)) => {
                    self.cancel_runs(engine, app, &plugin);
                }
                Some(_) => {}
            }
        }
    }

    /// Whether a queued download draft of `app` may stay.
    pub(super) fn keeps_download(
        app: &AppGrant,
        plugin: Option<&str>,
        facts: &[AssistPlugin],
    ) -> bool {
        plugin.is_some_and(|id| !matches!(switched(app, id, facts), May::No(_)))
    }

    /// The line a download draft asks the person with, from its plugin, and
    /// the proposal it was asked about. Asked
    /// before the drafts' lock is taken, as a plugin may be slow. `None` for
    /// anything but a fresh download file.
    pub(super) fn ask_the_plugin(
        &self,
        app: &AppGrant,
        id: Uuid,
        until: Instant,
    ) -> Result<Option<Asked>, No> {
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
        let Proposal::PluginRun { plugin, tool, args } = &waiting.proposal else {
            return Ok(None);
        };
        usable(self.may_use_now(app.id, plugin))?;
        let until = until.checked_sub(ANSWER_MARGIN).unwrap_or(until);
        match engine.assist_ask(plugin, tool, &args.to_string(), until) {
            Ok(line) => Ok(Some(Asked {
                proposal: waiting.proposal,
                line,
            })),
            // The plugin's own no: its arguments will not get better.
            Err(AssistRefused::Plugin(why)) => {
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
            // Not the file's fault. The server takes it back and says why.
            Err(why) => Err(not_run(why)),
        }
    }

    /// Why a download draft of `app` can't be queued, if it can't.
    pub(super) fn may_queue(&self, app: Uuid, plugin: &str) -> Result<(), No> {
        usable(self.may_use_now(app, plugin)).map(|_| ())
    }
}
