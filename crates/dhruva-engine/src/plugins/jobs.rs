// SPDX-License-Identifier: GPL-3.0-or-later

//! The jobs people started in plugin panels, for the chips on the chart
//! (panel gaps design, 2026-12-28, §4).
//!
//! At most one job per plugin: the one that waits or runs, or the last one
//! that ended, until the person looks at it, dismisses it, starts another or
//! turns the plugin off. Kept in memory only. The supervisor calls every
//! change with its `now`; there is no timer here. Changes are told to the app
//! at most four times a second (`JobsChanged`), always ending with the latest.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use dhruva_plugin_protocol::MAX_LABEL_CHARS;

use super::lock;
use super::panels::Gate;
use super::services::strip_text;

/// Two `JobsChanged` events are at least this far apart.
pub const EVENT_EVERY: Duration = Duration::from_millis(250);

const WAITING: &str = "Waiting…";
const STOPPING: &str = "Stopping…";
const DONE: &str = "Done";
const STOPPED: &str = "Stopped";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    /// Started; it runs when the press that started it is dealt with.
    Waiting,
    Running,
    /// The person cancelled it and it has not ended yet.
    Stopping,
    Done,
    /// It returned an error, or the plugin or its host stopped.
    Failed,
}

impl JobState {
    /// It has not ended.
    pub fn is_live(self) -> bool {
        matches!(
            self,
            JobState::Waiting | JobState::Running | JobState::Stopping
        )
    }
}

/// One job, as the app shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct JobView {
    pub plugin: String,
    pub job: u64,
    /// The panel to open: the one that was pressed.
    pub panel: Option<String>,
    pub state: JobState,
    /// 0 to 1, if the plugin said.
    pub fraction: Option<f32>,
    /// One line of plain text, never empty for a job that waits or ended.
    pub text: String,
    /// It put fields on the chart: its result needs no chip to be read.
    pub showed: bool,
}

#[derive(Default)]
struct Inner {
    /// By plugin id.
    jobs: BTreeMap<String, JobView>,
    gate: Gate,
}

#[derive(Default)]
pub struct Jobs {
    m: Mutex<Inner>,
}

/// Plugin text for a chip: one line, bounded.
fn line(s: &str) -> String {
    let s = strip_text(s);
    s.trim().chars().take(MAX_LABEL_CHARS).collect()
}

fn line_or(s: &str, empty: &str) -> String {
    let s = line(s);
    if s.is_empty() { empty.into() } else { s }
}

// Every change returns true if the app is to be told now. If not, it is told
// by `due`, or nothing changed.
impl Jobs {
    /// `jobs.start` was accepted. It takes the place of the plugin's last one.
    pub fn started(&self, plugin: &str, job: u64, panel: Option<String>, now: Duration) -> bool {
        let mut g = lock(&self.m);
        g.jobs.insert(
            plugin.to_string(),
            JobView {
                plugin: plugin.to_string(),
                job,
                panel,
                state: JobState::Waiting,
                fraction: None,
                text: WAITING.into(),
                showed: false,
            },
        );
        g.gate.touch(now, EVENT_EVERY)
    }

    /// Change this job if it is the plugin's and has not ended.
    fn live(
        &self,
        plugin: &str,
        job: u64,
        now: Duration,
        change: impl FnOnce(&mut JobView),
    ) -> bool {
        let mut g = lock(&self.m);
        let Some(j) = g
            .jobs
            .get_mut(plugin)
            .filter(|j| j.job == job && j.state.is_live())
        else {
            return false;
        };
        let before = j.clone();
        change(j);
        if *j == before {
            return false;
        }
        g.gate.touch(now, EVENT_EVERY)
    }

    /// It was sent to the host.
    pub fn running(&self, plugin: &str, job: u64, now: Duration) -> bool {
        self.live(plugin, job, now, |j| {
            j.state = JobState::Running;
            j.text = String::new();
        })
    }

    pub fn progress(
        &self,
        plugin: &str,
        job: u64,
        fraction: Option<f32>,
        text: &str,
        now: Duration,
    ) -> bool {
        self.live(plugin, job, now, |j| {
            // A job that is being stopped keeps saying so.
            if j.state == JobState::Running {
                j.fraction = fraction;
                j.text = line(text);
            }
        })
    }

    /// The job's `fields.show` left something on the chart, or nothing.
    pub fn showed(&self, plugin: &str, job: u64, showed: bool, now: Duration) -> bool {
        self.live(plugin, job, now, |j| j.showed = showed)
    }

    /// The person cancelled it while it runs.
    pub fn stopping(&self, plugin: &str, job: u64, now: Duration) -> bool {
        self.live(plugin, job, now, |j| {
            j.state = JobState::Stopping;
            j.text = STOPPING.into();
        })
    }

    /// The person cancelled it before it ran.
    pub fn dropped(&self, plugin: &str, job: u64, now: Duration) -> bool {
        self.remove(plugin, now, |j| j.job == job)
    }

    /// `run-job` returned: its text (`None` for a result that is not text) or
    /// its error. A cancelled job goes, whatever it returned.
    pub fn ended(
        &self,
        plugin: &str,
        job: u64,
        result: Result<Option<&str>, &str>,
        now: Duration,
    ) -> bool {
        let cancelled = lock(&self.m)
            .jobs
            .get(plugin)
            .is_some_and(|j| j.job == job && j.state == JobState::Stopping);
        if cancelled {
            return self.remove(plugin, now, |_| true);
        }
        self.live(plugin, job, now, |j| match result {
            Ok(text) => {
                j.state = JobState::Done;
                j.fraction = None;
                j.text = line_or(text.unwrap_or(""), DONE);
            }
            Err(text) => {
                j.state = JobState::Failed;
                j.fraction = None;
                j.text = line_or(text, STOPPED);
            }
        })
    }

    /// The plugin stopped (a crash, its host, no room on the disk): its job
    /// did too.
    pub fn interrupted(&self, plugin: &str, now: Duration) -> bool {
        let Some(job) = lock(&self.m).jobs.get(plugin).map(|j| j.job) else {
            return false;
        };
        self.ended(plugin, job, Err(""), now)
    }

    /// The plugin was turned off, updated or removed.
    pub fn clear_plugin(&self, plugin: &str, now: Duration) -> bool {
        self.remove(plugin, now, |_| true)
    }

    /// The person is done with a job that ended. One that has not ended stays.
    /// Not told now: true if there is something for `due` to tell.
    pub fn dismiss(&self, plugin: &str, job: u64) -> bool {
        let mut g = lock(&self.m);
        let there = g
            .jobs
            .get(plugin)
            .is_some_and(|j| j.job == job && !j.state.is_live());
        if there {
            g.jobs.remove(plugin);
            g.gate.mark();
        }
        there
    }

    fn remove(&self, plugin: &str, now: Duration, which: impl FnOnce(&JobView) -> bool) -> bool {
        let mut g = lock(&self.m);
        if !g.jobs.get(plugin).is_some_and(which) {
            return false;
        }
        g.jobs.remove(plugin);
        g.gate.touch(now, EVENT_EVERY)
    }

    /// Those that have not ended first, then the newest.
    pub fn list(&self) -> Vec<JobView> {
        let mut out: Vec<JobView> = lock(&self.m).jobs.values().cloned().collect();
        out.sort_by_key(|j| (!j.state.is_live(), Reverse(j.job)));
        out
    }

    /// Is there a change the app has not been told of whose time has come?
    /// Said once.
    pub fn due(&self, now: Duration) -> bool {
        lock(&self.m).gate.due(now, EVENT_EVERY)
    }

    /// When the next change may be told.
    pub fn next_due(&self) -> Option<Duration> {
        lock(&self.m).gate.next_due(EVENT_EVERY)
    }
}
