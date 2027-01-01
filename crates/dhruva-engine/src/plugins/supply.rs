// SPDX-License-Identifier: GPL-3.0-or-later

//! Fields from one plugin to another (design of 2027-01-01, §3.3): who asked, which suppliers answered with what, which
//! job a `get` started, and the events waiting for each plugin.
//!
//! A state machine only. It runs no plugin code, reads no file and has no
//! clock: the supervisor calls every change, with `now` where time matters,
//! and sends the events out.
//!
//! What it holds is bounded: one ask a plugin; for each, one answer a
//! supplier (at most 64 KiB); and few events waiting for each plugin.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use dhruva_plugin_protocol::{
    CommandInfo, HostError, MAX_LABEL_CHARS, MAX_SUPPLY_LISTED, SupplyEvent, SupplyOffer,
    SupplyOffered, SupplyWant, Value, check_supply_offers, check_supply_want,
};

use super::services::strip_text;

/// How long suppliers have to answer.
pub const ANSWER_WAIT: Duration = Duration::from_secs(2);
/// A plugin's asks are sent to the suppliers this far apart at least. One
/// that comes sooner is held until then; a later one takes its place.
pub const SEND_EVERY: Duration = Duration::from_secs(1);
/// Events that wait for one asker, at most (more only if a person pressed
/// that often while the plugin ran a job; the oldest go).
const ASKER_QUEUE_MAX: usize = 8;

/// A plugin that may be asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Supplier {
    pub id: String,
    /// Its run: a supplier that is reloaded or stops is a different one.
    pub epoch: u64,
}

/// What a `get` is to start.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub supplier: String,
    pub epoch: u64,
    pub job: String,
    pub args: Vec<(String, Value)>,
}

/// What the broker asks of a plugin to keep what is about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alive {
    pub epoch: u64,
    /// The job it runs or has waiting.
    pub job: Option<u64>,
}

struct Held {
    shown: SupplyOffered,
    picked: Picked,
}

struct Asked {
    epoch: u64,
    /// Its display name and offers, once it answered.
    answer: Option<(String, Vec<SupplyOffer>)>,
}

struct Running {
    supplier: String,
    epoch: u64,
    job: u64,
    cancelled: bool,
}

struct Ask {
    id: u64,
    /// The asker's run.
    epoch: u64,
    suppliers: BTreeMap<String, Asked>,
    stage: Stage,
    /// The offers reached the asker.
    delivered: bool,
    offers: Vec<Held>,
    /// Said with the offers.
    unanswered: u32,
    /// The offers, which the asker has, are to be sent to it once more.
    /// Kept out of its queue, so it pushes nothing out.
    again: bool,
    /// `again` was set once: offers that come back from a send were not
    /// the first, and the asker still has them.
    repeated: bool,
    /// The job its `get` started and that has not ended.
    job: Option<Running>,
}

impl Ask {
    fn offers_event(&self) -> SupplyEvent {
        SupplyEvent::Offers {
            ask: self.id,
            // Filled in when it is sent.
            metered: false,
            unanswered: self.unanswered,
            offers: self.offers.iter().map(|h| h.shown.clone()).collect(),
        }
    }
}

/// Where an ask is before its offers are made.
enum Stage {
    /// Not sent yet: when it may be, and what it asks.
    Held(Duration, SupplyWant),
    /// Sent: until when answers are taken.
    Collecting(Duration),
    /// The offers are made.
    Made,
}

#[derive(Default)]
pub struct Broker {
    /// By asker.
    asks: BTreeMap<String, Ask>,
    /// Events waiting, by the plugin they are for.
    queues: BTreeMap<String, VecDeque<SupplyEvent>>,
    /// When each plugin's last ask was sent.
    last_sent: BTreeMap<String, Duration>,
    asked_so_far: u64,
    offers_so_far: u64,
}

/// Plugin text: one line of plain text, bounded.
fn line(s: &str) -> String {
    let s = strip_text(s);
    s.trim().chars().take(MAX_LABEL_CHARS).collect()
}

fn invalid(why: &str) -> HostError {
    HostError::InvalidInput(why.into())
}

impl Broker {
    /// `supply.ask` (its permission is checked). It takes the place of
    /// the plugin's last one, and is held until [`Broker::send`] sends it:
    /// call that at once.
    pub fn ask(
        &mut self,
        asker: &str,
        epoch: u64,
        want: &SupplyWant,
        now: Duration,
    ) -> Result<u64, HostError> {
        check_supply_want(want).map_err(HostError::InvalidInput)?;
        self.drop_asker(asker);
        self.asked_so_far += 1;
        let id = self.asked_so_far;
        let at = self
            .last_sent
            .get(asker)
            .map_or(now, |t| now.max(*t + SEND_EVERY));
        self.asks.insert(
            asker.to_string(),
            Ask {
                id,
                epoch,
                suppliers: BTreeMap::new(),
                stage: Stage::Held(at, want.clone()),
                delivered: false,
                offers: Vec::new(),
                unanswered: 0,
                again: false,
                repeated: false,
                job: None,
            },
        );
        Ok(id)
    }

    /// The askers whose ask is to be sent now.
    pub fn due_to_send(&self, now: Duration) -> Vec<String> {
        self.asks
            .iter()
            .filter(|(_, a)| matches!(a.stage, Stage::Held(at, _) if at <= now))
            .map(|(asker, _)| asker.clone())
            .collect()
    }

    /// Sends the asks whose time has come to the `suppliers` there are now.
    /// With none for an asker, its empty offers wait at once.
    pub fn send(&mut self, suppliers: &[Supplier], now: Duration) {
        for asker in self.due_to_send(now) {
            let Some(a) = self.asks.get_mut(&asker) else {
                continue;
            };
            let Stage::Held(_, want) =
                std::mem::replace(&mut a.stage, Stage::Collecting(now + ANSWER_WAIT))
            else {
                continue;
            };
            for s in suppliers.iter().filter(|s| s.id != asker) {
                self.queues
                    .entry(s.id.clone())
                    .or_default()
                    .push_back(SupplyEvent::Asked {
                        ask: a.id,
                        want: want.clone(),
                    });
                a.suppliers.insert(
                    s.id.clone(),
                    Asked {
                        epoch: s.epoch,
                        answer: None,
                    },
                );
            }
            self.last_sent.insert(asker.clone(), now);
            self.finish_if_answered(&asker);
        }
    }

    /// `supply.answer`. `name` is the supplier's display name and
    /// `commands` what it offers. An answer that comes after the offers
    /// went, or for an ask that is gone, is dropped without an error.
    pub fn answer(
        &mut self,
        supplier: &str,
        name: &str,
        commands: &[CommandInfo],
        ask: u64,
        offers: Vec<SupplyOffer>,
    ) -> Result<(), HostError> {
        check_supply_offers(&offers, commands).map_err(HostError::InvalidInput)?;
        let Some((asker, a)) = self.asks.iter_mut().find(|(_, a)| a.id == ask) else {
            return if ask >= 1 && ask <= self.asked_so_far {
                Ok(())
            } else {
                Err(invalid("no such ask"))
            };
        };
        let asker = asker.clone();
        let s = a
            .suppliers
            .get_mut(supplier)
            .ok_or_else(|| invalid("this plugin was not asked"))?;
        if s.answer.is_some() {
            return Err(invalid("already answered"));
        }
        if !matches!(a.stage, Stage::Collecting(_)) {
            return Ok(());
        }
        s.answer = Some((line(name), offers));
        self.finish_if_answered(&asker);
        Ok(())
    }

    fn finish_if_answered(&mut self, asker: &str) {
        if self.asks.get(asker).is_some_and(|a| {
            matches!(a.stage, Stage::Collecting(_))
                && a.suppliers.values().all(|s| s.answer.is_some())
        }) {
            self.finish(asker);
        }
    }

    /// Makes the offers of what was answered: suppliers by name, each one's
    /// own order kept.
    fn finish(&mut self, asker: &str) {
        let Some(a) = self.asks.get_mut(asker) else {
            return;
        };
        a.stage = Stage::Made;
        // One that stopped was given an empty answer before this.
        let unanswered = a.suppliers.values().filter(|s| s.answer.is_none()).count();
        let mut answers: Vec<(String, &String, u64, Vec<SupplyOffer>)> = a
            .suppliers
            .iter_mut()
            .filter_map(|(id, s)| {
                let epoch = s.epoch;
                s.answer
                    .as_mut()
                    .map(|(name, offers)| (name.clone(), id, epoch, std::mem::take(offers)))
            })
            .collect();
        answers.sort_by(|x, y| (&x.0, x.1).cmp(&(&y.0, y.1)));
        let mut held = Vec::new();
        for (name, id, epoch, offers) in answers {
            for o in offers {
                if held.len() == MAX_SUPPLY_LISTED {
                    break;
                }
                self.offers_so_far += 1;
                held.push(Held {
                    shown: SupplyOffered {
                        id: format!("o{}", self.offers_so_far),
                        title: line(&o.title),
                        about: line(&o.about),
                        ends_ms: o.ends_ms,
                        size_bytes: o.size_bytes,
                        supplier: name.clone(),
                    },
                    picked: Picked {
                        supplier: id.clone(),
                        epoch,
                        job: o.job,
                        args: o.args,
                    },
                });
            }
        }
        a.unanswered = u32::try_from(unanswered).unwrap_or(u32::MAX);
        a.offers = held;
        let event = a.offers_event();
        let id = a.id;
        // A supplier that has not been told yet need not be.
        self.unask(id);
        self.queue_for_asker(asker, event);
    }

    /// Takes a waiting `asked` back from every supplier.
    fn unask(&mut self, ask: u64) {
        for q in self.queues.values_mut() {
            q.retain(|e| !matches!(e, SupplyEvent::Asked { ask: a, .. } if *a == ask));
        }
        self.queues.retain(|_, q| !q.is_empty());
    }

    fn queue_for_asker(&mut self, asker: &str, event: SupplyEvent) {
        let q = self.queues.entry(asker.to_string()).or_default();
        // Only the latest progress waits.
        if matches!(event, SupplyEvent::Progress { .. }) {
            q.retain(|e| !matches!(e, SupplyEvent::Progress { .. }));
        }
        let news = |e: &SupplyEvent| !matches!(e, SupplyEvent::Asked { .. });
        if q.iter().filter(|e| news(e)).count() >= ASKER_QUEUE_MAX
            && let Some(i) = q.iter().position(news)
        {
            q.remove(i);
        }
        q.push_back(event);
    }

    /// The asker hears no more of its ask. A job it started goes on.
    pub fn drop_asker(&mut self, asker: &str) {
        if let Some(q) = self.queues.get_mut(asker) {
            q.retain(|e| matches!(e, SupplyEvent::Asked { .. }));
            if q.is_empty() {
                self.queues.remove(asker);
            }
        }
        if let Some(a) = self.asks.remove(asker) {
            self.unask(a.id);
        }
    }

    /// The suppliers of the asks whose offers are still to be made.
    pub fn waiting(&self) -> Vec<String> {
        let ids: BTreeSet<&String> = self
            .asks
            .values()
            .filter(|a| matches!(a.stage, Stage::Collecting(_)))
            .flat_map(|a| a.suppliers.keys())
            .collect();
        ids.into_iter().cloned().collect()
    }

    /// The plugin may not supply any more: on every ask that still waits it
    /// has answered with none, and an `asked` it was not yet sent is dropped.
    pub fn withdraw(&mut self, supplier: &str) {
        let mut askers = Vec::new();
        for (asker, a) in &mut self.asks {
            if !matches!(a.stage, Stage::Collecting(_)) {
                continue;
            }
            if let Some(s) = a.suppliers.get_mut(supplier) {
                s.answer = Some((String::new(), Vec::new()));
                askers.push(asker.clone());
            }
        }
        if let Some(q) = self.queues.get_mut(supplier) {
            q.retain(|e| !matches!(e, SupplyEvent::Asked { .. }));
            if q.is_empty() {
                self.queues.remove(supplier);
            }
        }
        for asker in askers {
            self.finish_if_answered(&asker);
        }
    }

    /// The offers whose time for answers is over.
    pub fn due(&mut self, now: Duration) {
        let over: Vec<String> = self
            .asks
            .iter()
            .filter(|(_, a)| matches!(a.stage, Stage::Collecting(t) if t <= now))
            .map(|(asker, _)| asker.clone())
            .collect();
        for asker in over {
            self.finish(&asker);
        }
    }

    pub fn next_due(&self) -> Option<Duration> {
        self.asks
            .values()
            .filter_map(|a| match a.stage {
                Stage::Held(t, _) | Stage::Collecting(t) => Some(t),
                Stage::Made => None,
            })
            .min()
    }

    /// What is said with the offers (`metered`) changed: every asker that
    /// has its offers is to get them again. Offers still on their way need
    /// nothing, for they say it as it is when they are sent.
    pub fn offers_again(&mut self) {
        for a in self.asks.values_mut() {
            if a.delivered {
                a.again = true;
                a.repeated = true;
            }
        }
    }

    /// The next event for this plugin. `metered` of the offers is the
    /// caller's to set.
    pub fn next_event(&mut self, plugin: &str) -> Option<SupplyEvent> {
        // A repeat goes before what waits.
        if let Some(a) = self.asks.get_mut(plugin)
            && a.again
        {
            a.again = false;
            return Some(a.offers_event());
        }
        let q = self.queues.get_mut(plugin)?;
        let e = q.pop_front();
        if q.is_empty() {
            self.queues.remove(plugin);
        }
        if matches!(e, Some(SupplyEvent::Offers { .. }))
            && let Some(a) = self.asks.get_mut(plugin)
        {
            a.delivered = true;
        }
        e
    }

    /// It could not be sent: it goes first again.
    pub fn put_back(&mut self, plugin: &str, event: SupplyEvent) {
        if matches!(event, SupplyEvent::Offers { .. })
            && let Some(a) = self.asks.get_mut(plugin)
        {
            if a.repeated {
                a.again = true;
                return;
            }
            a.delivered = false;
        }
        self.queues
            .entry(plugin.to_string())
            .or_default()
            .push_front(event);
    }

    /// `supply.get` (its permission and the press are checked): what to
    /// start.
    pub fn pick(&self, asker: &str, ask: u64, offer: &str) -> Result<Picked, HostError> {
        let a = self
            .asks
            .get(asker)
            .filter(|a| a.id == ask && a.delivered)
            .ok_or_else(|| invalid("not the ask whose offers this plugin has"))?;
        let held = a
            .offers
            .iter()
            .find(|h| h.shown.id == offer)
            .ok_or_else(|| invalid("no such offer"))?;
        if a.job.is_some() {
            return Err(HostError::Busy);
        }
        Ok(held.picked.clone())
    }

    /// The job of what `pick` gave was started.
    pub fn started(&mut self, asker: &str, picked: &Picked, job: u64) {
        if let Some(a) = self.asks.get_mut(asker) {
            a.job = Some(Running {
                supplier: picked.supplier.clone(),
                epoch: picked.epoch,
                job,
                cancelled: false,
            });
            if let Some(q) = self.queues.get_mut(asker) {
                q.retain(|e| !matches!(e, SupplyEvent::Progress { .. }));
            }
        }
    }

    /// `supply.cancel`: the supplier and job to cancel, if this ask has
    /// one running. An ask that still waits for its offers is dropped.
    pub fn cancel(&mut self, asker: &str, ask: u64) -> Result<Option<(String, u64)>, HostError> {
        let a = self
            .asks
            .get(asker)
            .filter(|a| a.id == ask)
            .ok_or_else(|| invalid("not this plugin's ask"))?;
        if let Some(r) = &a.job {
            return Ok(Some((r.supplier.clone(), r.job)));
        }
        if !a.delivered {
            self.drop_asker(asker);
        }
        Ok(None)
    }

    /// The asker whose job this is, if anyone still listens.
    fn listener(&mut self, supplier: &str, job: u64) -> Option<(String, &mut Running)> {
        self.asks.iter_mut().find_map(|(asker, a)| {
            a.job
                .as_mut()
                .filter(|r| r.supplier == supplier && r.job == job)
                .map(|r| (asker.clone(), r))
        })
    }

    pub fn progress(&mut self, supplier: &str, job: u64, fraction: Option<f32>, text: &str) {
        let Some((asker, r)) = self.listener(supplier, job) else {
            return;
        };
        // One that is being stopped has nothing more to say.
        if r.cancelled {
            return;
        }
        let fraction = fraction
            .filter(|f| f.is_finite())
            .map(|f| f.clamp(0.0, 1.0));
        self.queue_for_asker(
            &asker,
            SupplyEvent::Progress {
                fraction,
                text: line(text),
            },
        );
    }

    /// The job was told to stop (by anyone): however it ends, it is
    /// `stopped`.
    pub fn cancelled(&mut self, supplier: &str, job: u64) {
        if let Some((_, r)) = self.listener(supplier, job) {
            r.cancelled = true;
        }
    }

    /// The job ended: `Ok`, or its error.
    pub fn ended(&mut self, supplier: &str, job: u64, result: Result<(), &str>) {
        let Some((asker, r)) = self.listener(supplier, job) else {
            return;
        };
        let event = match result {
            _ if r.cancelled => SupplyEvent::Stopped,
            Ok(()) => SupplyEvent::Done,
            Err(why) => {
                let why = line(why);
                SupplyEvent::Failed(if why.is_empty() { "Failed".into() } else { why })
            }
        };
        if let Some(a) = self.asks.get_mut(&asker) {
            a.job = None;
        }
        self.queue_for_asker(&asker, event);
    }

    /// Drops what is about a run that is over: an asker's ask, a supplier's
    /// answer that has not come (it counts as none) and a job that is gone
    /// (`failed`). `alive` is `None` for a plugin that is not running.
    pub fn sync(&mut self, alive: impl Fn(&str) -> Option<Alive>) {
        let same = |id: &str, epoch: u64| alive(id).is_some_and(|a| a.epoch == epoch);
        let gone: Vec<String> = self
            .asks
            .iter()
            .filter(|(id, a)| !same(id, a.epoch))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            self.drop_asker(&id);
        }
        let mut lost = Vec::new();
        let mut silent = Vec::new();
        for (asker, a) in &mut self.asks {
            if let Some(r) = &a.job
                && !alive(&r.supplier).is_some_and(|s| s.epoch == r.epoch && s.job == Some(r.job))
            {
                lost.push((r.supplier.clone(), r.job));
            }
            if !matches!(a.stage, Stage::Collecting(_)) {
                continue;
            }
            for (id, s) in &mut a.suppliers {
                if s.answer.is_none() && !same(id, s.epoch) {
                    s.answer = Some((String::new(), Vec::new()));
                    silent.push((asker.clone(), id.clone(), a.id));
                }
            }
        }
        for (supplier, job) in lost {
            self.ended(&supplier, job, Err("Stopped"));
        }
        for (asker, supplier, ask) in silent {
            if let Some(q) = self.queues.get_mut(&supplier) {
                q.retain(|e| !matches!(e, SupplyEvent::Asked { ask: a, .. } if *a == ask));
                if q.is_empty() {
                    self.queues.remove(&supplier);
                }
            }
            self.finish_if_answered(&asker);
        }
        self.last_sent.retain(|id, _| alive(id).is_some());
    }
}

#[cfg(test)]
#[path = "supply_tests.rs"]
mod tests;
