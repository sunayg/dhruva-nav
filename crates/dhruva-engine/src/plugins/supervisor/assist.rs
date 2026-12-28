// SPDX-License-Identifier: GPL-3.0-or-later

//! The supervisor's side of a run for an AI app (`plugins/assist.rs`): the
//! one run or question there is at a time, from the check to its end.

use dhruva_plugin_protocol::{
    MAX_ASSIST_ANSWER_BYTES, MAX_ASSIST_ARGS_BYTES, check_ask_line, check_assist_tools, job_slots,
};

use super::super::assist::{Ask, AssistRefused, AssistState, AssistTool, RUN_LIMIT};
use super::super::jobs::line;
use super::*;

const PERSON: &str = "A person is using this plugin. Ask again later.";
pub(super) const TOO_LONG: &str = "The run took over 5 minutes and was stopped.";
const BROKE: &str = "The plugin broke on this question.";
const STOPPED: &str = "The plugin stopped.";

/// The one run or question for an AI app.
pub(super) struct Going {
    plugin: String,
    tool: String,
    args: String,
    what: What,
    /// The call, once it is sent (the plugin was free).
    call: Option<CallId>,
    /// Why it was told to stop; its answer no longer counts.
    stop: Option<&'static str>,
}

enum What {
    Run {
        /// Also the job's number.
        run: u64,
        is_job: bool,
        /// Plugin time at which it is told to stop (a job).
        deadline: Option<Duration>,
    },
    Question {
        /// The caller has gone after this.
        until: Instant,
        reply: Sender<Result<String, AssistRefused>>,
    },
}

fn is_object(json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(json).is_ok_and(|v| v.is_object())
}

/// The answer of a run, checked: the host is not trusted.
fn answer_of(result: Result<CallOutput, String>) -> Result<String, String> {
    match result {
        Ok(CallOutput::Value(Value::Text(t))) if t.len() <= MAX_ASSIST_ANSWER_BYTES => Ok(t),
        Ok(CallOutput::Value(Value::Text(_))) => Err("The plugin's answer is over 48 KiB.".into()),
        Ok(_) => Err("The plugin gave no answer.".into()),
        Err(t) => Err(validate::clip(&t, MAX_TEXT_CHARS)),
    }
}

/// The line a person is asked, checked again: the host is not trusted.
fn asked(line: Result<String, String>) -> Result<String, String> {
    line.and_then(|l| check_ask_line(&l).map(|()| l))
}

/// May an AI's run or question be sent to a host now? It takes one worker at
/// most (there is one at a time), and never the last free one if there are
/// more than two. A job waits while people's jobs hold the job slots, or it
/// would stand in the host's queue before the next one of theirs.
fn room_for_ai(workers: usize, busy: usize, people: usize, is_job: bool) -> bool {
    (workers <= 2 || busy + 1 < workers) && !(is_job && people >= job_slots(workers))
}

impl Sup {
    /// The person's jobs that run or wait in this host.
    fn peoples_jobs(&self, kind: HostKind) -> usize {
        self.plugs
            .values()
            .filter(|p| p.kind() == kind && p.job.is_some())
            .count()
    }

    /// A job of the person's was just sent. If the AI's run holds the slot
    /// it needs, the run is told to stop.
    pub(super) fn make_room_for_person(&mut self, kind: HostKind) {
        let holds = self.going.as_ref().is_some_and(|g| {
            g.call.is_some()
                && matches!(g.what, What::Run { is_job: true, .. })
                && self.plugs.get(&g.plugin).is_some_and(|p| p.kind() == kind)
        });
        if holds && self.peoples_jobs(kind) + 1 > job_slots(self.workers) {
            self.assist_stop(PERSON);
        }
    }

    /// An approved run is the person's job, but it too is told to stop after
    /// [`RUN_LIMIT`].
    fn stop_late_runs(&mut self, now: Duration) {
        let mut late = Vec::new();
        for (id, p) in &mut self.plugs {
            if p.approved_until.is_some_and(|d| now >= d)
                && let Some(job) = p.job
            {
                p.approved_until = None;
                p.approved_late = true;
                late.push((id.clone(), p.info.host, job));
            }
        }
        for (id, kind, job) in late {
            self.send(
                kind,
                ToHost::Cancel {
                    plugin: PluginId(id),
                    job,
                },
            );
        }
    }

    /// The tools of a plugin that has just loaded. A list that breaks a rule
    /// gives it none.
    pub(super) fn set_assist_tools(&mut self, id: &str, tools: Vec<AssistTool>) {
        if tools.is_empty() {
            return;
        }
        if let Err(why) = check_assist_tools(&tools) {
            self.log_line(&format!(
                "dhruva: plugin {id}: no tools for AI apps: {}",
                validate::clip(&why, 200)
            ));
            return;
        }
        lock(&self.shared.assist)
            .tools
            .insert(id.to_string(), tools);
    }

    /// A press or a job of the person's is waiting for this plugin.
    fn person_waiting(&self, id: &str) -> bool {
        Self::drop_off_actions(&self.shared, id);
        self.plugs.get(id).is_some_and(|p| p.pending_job.is_some())
            || lock(&self.shared.ui).get(id).is_some_and(|q| !q.is_empty())
    }

    /// The plugin has work of the person's, or a run.
    fn assist_busy(&self, id: &str) -> bool {
        self.going.as_ref().is_some_and(|g| g.plugin == id)
            || self.person_waiting(id)
            || self.plugs.get(id).is_some_and(|p| {
                p.job.is_some()
                    || p.ui_call
                        .as_ref()
                        .is_some_and(|(c, _)| p.inflight == Some(*c))
            })
    }

    /// The checks of every way in, but for being busy.
    fn assist_check(
        &self,
        id: &str,
        tool: &str,
        args: &str,
        network: bool,
    ) -> Result<AssistTool, AssistRefused> {
        let p = self.plugs.get(id).ok_or(AssistRefused::NoSuchTool)?;
        let book = lock(&self.shared.assist);
        if book.blocked(id) {
            return Err(AssistRefused::Blocked);
        }
        if p.state != PluginState::Running {
            return Err(AssistRefused::NotRunning);
        }
        let t = book
            .tools
            .get(id)
            .and_then(|l| l.iter().find(|t| t.name == tool))
            .ok_or(AssistRefused::NoSuchTool)?;
        let bad = |why: &str| Err(AssistRefused::Bad(why.to_string()));
        match (network, t.uses_network) {
            (false, true) => return Err(AssistRefused::NeedsYes),
            (true, false) => return bad("That tool does not use the network."),
            _ => {}
        }
        if args.len() > MAX_ASSIST_ARGS_BYTES {
            return bad("The question is over 8 KiB.");
        }
        if !is_object(args) {
            return bad("The arguments are not a JSON object.");
        }
        Ok(t.clone())
    }

    pub(super) fn assist_cmd(&mut self, ask: Ask) {
        match ask {
            Ask::Start {
                app,
                plugin,
                tool,
                args,
                reply,
            } => {
                let checked = self
                    .assist_check(&plugin, &tool, &args, false)
                    .and_then(|t| {
                        if self.going.is_some() || self.assist_busy(&plugin) {
                            Err(AssistRefused::Busy)
                        } else {
                            Ok(t)
                        }
                    });
                match checked {
                    Ok(t) => {
                        let run = self.next_job;
                        self.next_job += 1;
                        lock(&self.shared.assist).started(run, app);
                        // A caller that gave up gets no run.
                        if reply.send(Ok(run)).is_err() {
                            lock(&self.shared.assist).forget(run);
                            return;
                        }
                        let deadline = t.is_job.then(|| self.now() + RUN_LIMIT);
                        self.going = Some(Going {
                            plugin,
                            tool,
                            args,
                            what: What::Run {
                                run,
                                is_job: t.is_job,
                                deadline,
                            },
                            call: None,
                            stop: None,
                        });
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Ask::Question {
                plugin,
                tool,
                args,
                until,
                reply,
            } => {
                let checked = self
                    .assist_check(&plugin, &tool, &args, true)
                    .and_then(|_| {
                        if self.going.is_some() || self.assist_busy(&plugin) {
                            Err(AssistRefused::Busy)
                        } else {
                            Ok(())
                        }
                    });
                match checked {
                    Ok(()) => {
                        self.going = Some(Going {
                            plugin,
                            tool,
                            args,
                            what: What::Question { until, reply },
                            call: None,
                            stop: None,
                        });
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Ask::Approved {
                plugin,
                tool,
                args,
                reply,
            } => {
                let checked = self
                    .assist_check(&plugin, &tool, &args, true)
                    .and_then(|_| {
                        if self.shared.copies || !self.store.internet_on() {
                            Err(AssistRefused::InternetOff)
                        } else if self.assist_busy(&plugin) {
                            Err(AssistRefused::Busy)
                        } else {
                            Ok(())
                        }
                    });
                if let Err(e) = checked {
                    let _ = reply.send(Err(e));
                    return;
                }
                let (job, now) = (self.next_job, self.now());
                let Some(p) = self.plugs.get_mut(&plugin) else {
                    return;
                };
                self.next_job += 1;
                p.pending_job = Some(PendingJob {
                    job,
                    name: tool,
                    args: Vec::new(),
                    assist: Some(args),
                });
                let tell = self.shared.jobs.started(&plugin, job, None, now);
                // A caller that gave up starts nothing. (The chip is there
                // before the answer.)
                if reply.send(Ok(())).is_err() {
                    p.pending_job = None;
                    self.shared.jobs.dropped(&plugin, job, now);
                    return;
                }
                self.jobs_changed(tell);
            }
        }
    }

    /// End the run or question with this answer.
    fn assist_end(&mut self, result: Result<String, String>) {
        let Some(g) = self.going.take() else {
            return;
        };
        let result = match g.stop {
            Some(why) => Err(why.to_string()),
            None => result,
        };
        match g.what {
            What::Run { run, .. } => {
                let state = match result {
                    Ok(t) => match serde_json::from_str::<serde_json::Value>(&t) {
                        Ok(v) if v.is_object() => AssistState::Done(v),
                        _ => {
                            AssistState::Failed("The plugin's answer is not a JSON object.".into())
                        }
                    },
                    Err(why) => AssistState::Failed(why),
                };
                let now = self.now();
                lock(&self.shared.assist).ended(run, state, now);
            }
            What::Question { reply, .. } => {
                let _ = reply.send(asked(result).map_err(AssistRefused::Bad));
            }
        }
    }

    /// Stop what is going: a job that was sent is told to cancel and ends
    /// when it returns (the host gives it 5 s), a call not sent ends now.
    fn assist_stop(&mut self, why: &'static str) {
        let Some(g) = self.going.as_mut() else {
            return;
        };
        if g.stop.is_some() {
            return;
        }
        if g.call.is_none() {
            g.stop = Some(why);
            self.assist_end(Err(why.into()));
            return;
        }
        // A quick call is over in 2 s anyway: its answer stands.
        let What::Run {
            run, is_job: true, ..
        } = g.what
        else {
            return;
        };
        g.stop = Some(why);
        let plugin = g.plugin.clone();
        if let Some(kind) = self.plugs.get(&plugin).map(Plug::kind) {
            self.send(
                kind,
                ToHost::Cancel {
                    plugin: PluginId(plugin),
                    job: run,
                },
            );
        }
    }

    /// Looked at on every pass, before anything is sent.
    pub(super) fn assist_pass(&mut self, now: Duration) {
        lock(&self.shared.assist).prune(now);
        self.stop_late_runs(now);
        let Some(g) = self.going.as_ref() else {
            return;
        };
        let id = g.plugin.clone();
        // It was turned off, reloaded or removed, or its host ended.
        let alive = self.plugs.get(&id).is_some_and(|p| {
            p.state == PluginState::Running && g.call.is_none_or(|c| p.inflight == Some(c))
        });
        if !alive {
            self.assist_end(Err(STOPPED.into()));
            return;
        }
        let why = match &g.what {
            // Its app cancelled it.
            What::Run { run, .. } if !lock(&self.shared.assist).has(*run) => Some("cancelled"),
            What::Run {
                deadline: Some(d), ..
            } if now >= *d => Some(TOO_LONG),
            What::Question { until, .. } if g.call.is_none() && Instant::now() >= *until => {
                Some("The plugin did not answer in time.")
            }
            _ => None,
        };
        // The person comes first.
        let why = why.or_else(|| self.person_waiting(&id).then_some(PERSON));
        if let Some(why) = why {
            self.assist_stop(why);
        }
    }

    /// Send the waiting run or question of this plugin, which is free.
    pub(super) fn assist_send(&mut self, id: &str) -> bool {
        let Some(kind) = self.plugs.get(id).map(Plug::kind) else {
            return false;
        };
        let busy = self
            .plugs
            .values()
            .filter(|p| p.kind() == kind && p.running())
            .count();
        let (workers, people) = (self.workers, self.peoples_jobs(kind));
        let Some(g) = self
            .going
            .as_mut()
            .filter(|g| g.plugin == id && g.call.is_none())
        else {
            return false;
        };
        let is_job = matches!(g.what, What::Run { is_job: true, .. });
        if !room_for_ai(workers, busy, people, is_job) {
            return false;
        }
        let Some(p) = self.plugs.get_mut(id) else {
            return false;
        };
        let Some(conn) = self.slots[si(p.kind())].conn.as_ref() else {
            return false;
        };
        let call_id = CallId(self.next_call);
        let (name, args) = (g.tool.clone(), g.args.clone());
        let call = match &g.what {
            What::Run { run, is_job, .. } => Call::Assist {
                job: *run,
                name,
                args,
                is_job: *is_job,
            },
            What::Question { .. } => Call::AssistAsk { name, args },
        };
        let msg = ToHost::Call {
            id: call_id,
            plugin: PluginId(id.to_string()),
            call,
        };
        if conn.outbox.push(msg).is_err() {
            return false;
        }
        self.next_call += 1;
        p.inflight = Some(call_id);
        p.ai_call = Some((call_id, false));
        g.call = Some(call_id);
        true
    }

    /// The call `id` ended: if it was the run's or the question's, its end.
    pub(super) fn assist_done(&mut self, id: CallId, result: Result<CallOutput, String>) {
        if self.going.as_ref().is_some_and(|g| g.call == Some(id)) {
            self.assist_end(answer_of(result));
        }
    }

    /// Progress from a run without a yes: it is the AI's to see, and changes
    /// no chip and no panel.
    pub(super) fn assist_progress(&mut self, text: &str) {
        if let Some(Going {
            what: What::Run { run, .. },
            ..
        }) = self.going.as_ref()
        {
            lock(&self.shared.assist).progress(*run, line(text));
        }
    }

    /// Is the call this plugin has running one with an AI's question?
    pub(super) fn answers_ai(&self, id: &str) -> bool {
        self.plugs
            .get(id)
            .is_some_and(|p| p.ai_call.is_some_and(|(c, _)| p.inflight == Some(c)))
    }

    /// The plugin, or its host, broke on an AI's question. Counted against
    /// AI use only: no strike.
    pub(super) fn assist_broke(&mut self, id: &str) {
        lock(&self.shared.assist).broke(id);
        if self.going.as_ref().is_some_and(|g| g.plugin == id) {
            self.assist_end(Err(BROKE.into()));
        }
    }

    /// The plugin itself broke: load it again, so an AI cannot stop a
    /// person's plugin.
    pub(super) fn assist_fault(&mut self, id: &str) {
        self.assist_broke(id);
        // An approved run that ran out of time: its chip says so.
        if let Some(job) = self
            .plugs
            .get(id)
            .filter(|p| p.approved_late)
            .and_then(|p| p.job)
        {
            let now = self.now();
            let tell = self.shared.jobs.ended(id, job, Err(TOO_LONG), now);
            self.jobs_changed(tell);
        }
        let Some(p) = self.plugs.get_mut(id) else {
            return;
        };
        let kind = p.kind();
        p.reset_runtime();
        // A press that waits is still the person's: the new run gets it.
        let pressed = lock(&self.shared.ui).remove(id);
        self.set_state(id, PluginState::Starting);
        if let Some(q) = pressed {
            lock(&self.shared.ui).insert(id.to_string(), q);
        }
        if self.slots[si(kind)].hello {
            let now = self.now();
            self.send_load(id, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ai_run_never_takes_the_last_free_worker_of_more_than_two() {
        // Two workers: one is always kept from jobs by the host.
        assert!(room_for_ai(2, 1, 0, false));
        assert!(room_for_ai(2, 0, 0, true));
        assert!(!room_for_ai(2, 1, 1, true), "the person holds the job slot");
        // More: one free worker is left alone.
        assert!(room_for_ai(3, 1, 0, false));
        assert!(!room_for_ai(3, 2, 0, false));
        assert!(!room_for_ai(3, 2, 2, true));
        assert!(!room_for_ai(5, 4, 1, true));
        assert!(room_for_ai(5, 3, 1, true));
    }

    #[test]
    fn a_line_from_the_host_is_checked_again() {
        assert_eq!(asked(Ok("Get it".into())), Ok("Get it".into()));
        assert!(asked(Ok("a".repeat(201))).is_err());
        assert!(asked(Ok("a\nb".into())).is_err());
        assert_eq!(asked(Err("no".into())), Err("no".into()));
    }
}
