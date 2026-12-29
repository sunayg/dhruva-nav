// SPDX-License-Identifier: Apache-2.0 OR MIT
//! `jobs.start` as the engine rules it (spec §6.3), for the kit: a plugin
//! may start one of its own jobs only while it runs `on-ui`; the job runs
//! after that call returns.

use dhruva_plugin_protocol::{CommandInfo, HostError, Reply, Value, check_job_args};

/// What the plugin is doing, as far as `jobs.start` cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Doing {
    /// It is loading (`init`).
    Init,
    /// No call runs.
    Idle,
    /// An `on-ui` call runs: the only place `start` is allowed.
    Ui,
    /// An event, a command, a job or a chart-time event runs.
    Other,
}

/// A job that was started and has not run yet.
pub(crate) struct Pending {
    pub job: u64,
    pub name: String,
    pub args: Vec<(String, Value)>,
}

pub(crate) struct JobRules {
    pub doing: Doing,
    pub commands: Vec<CommandInfo>,
    /// The ids of the panels it offers.
    pub panels: Vec<String>,
    pub pending: Option<Pending>,
    next: u64,
}

impl Default for JobRules {
    fn default() -> JobRules {
        JobRules {
            doing: Doing::Init,
            commands: Vec::new(),
            panels: Vec::new(),
            pending: None,
            next: 1,
        }
    }
}

impl JobRules {
    /// `ui.open-panel` and `close-panel`: only while `on-ui` runs, and only
    /// a panel of its own.
    pub fn panel(&self, panel: Option<&str>) -> Result<(), HostError> {
        if self.doing != Doing::Ui {
            return Err(HostError::NotAllowed);
        }
        match panel {
            Some(p) if !self.panels.iter().any(|x| x == p) => {
                Err(HostError::InvalidInput("that panel was not offered".into()))
            }
            _ => Ok(()),
        }
    }

    /// The engine's answer to `jobs.start`: the context first (a job that
    /// runs is not `busy`, it is `not-allowed`), then the name and the
    /// arguments, then the one-job rule.
    pub fn start(&mut self, name: &str, args: &[(String, Value)]) -> Result<Reply, HostError> {
        if self.doing != Doing::Ui {
            return Err(HostError::NotAllowed);
        }
        let info = self
            .commands
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| HostError::InvalidInput(format!("no such job: {name}")))?;
        if !info.is_job {
            return Err(HostError::InvalidInput(format!("{name} is not a job")));
        }
        check_job_args(args, info.takes_position).map_err(HostError::InvalidInput)?;
        if self.pending.is_some() {
            return Err(HostError::Busy);
        }
        let job = self.next;
        self.next += 1;
        self.pending = Some(Pending {
            job,
            name: name.to_string(),
            args: args.to_vec(),
        });
        Ok(Reply::JobStarted { job })
    }
}
