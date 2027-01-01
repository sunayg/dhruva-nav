// SPDX-License-Identifier: Apache-2.0 OR MIT
//! `supply` as the engine rules it, for the kit: a plugin under test is
//! the asker, the supplier or both, and the test plays the other side.

use std::collections::{BTreeMap, BTreeSet};

use dhruva_plugin_protocol::{
    CommandInfo, HostError, Reply, SupplyEvent, SupplyOffer, SupplyWant, check_supply_offers,
    check_supply_want,
};

/// The first number the kit gives an ask it puts to the plugin as a
/// supplier, so it differs from the plugin's own.
const OTHERS_ASKS: u64 = 1000;

#[derive(Default)]
pub(crate) struct SupplyRules {
    /// The plugin's asks, oldest first.
    pub asks: Vec<(u64, SupplyWant)>,
    pub gets: Vec<(u64, String)>,
    pub cancels: Vec<u64>,
    /// The plugin's answers, by ask.
    pub answers: BTreeMap<u64, Vec<SupplyOffer>>,
    /// The asks put to the plugin.
    asked: BTreeSet<u64>,
    put: u64,
    /// The plugin's live ask, the offer ids it was sent for it, and whether
    /// a job of its `get` runs.
    live: Option<u64>,
    offers: Option<Vec<String>>,
    running: bool,
}

fn invalid(why: &str) -> HostError {
    HostError::InvalidInput(why.into())
}

impl SupplyRules {
    /// The engine holds an ask that comes within a second of one it sent;
    /// no plugin sees that, so the kit takes every ask at once.
    pub fn ask(&mut self, want: SupplyWant) -> Result<Reply, HostError> {
        check_supply_want(&want).map_err(HostError::InvalidInput)?;
        let ask = self.asks.len() as u64 + 1;
        self.asks.push((ask, want));
        self.live = Some(ask);
        self.offers = None;
        self.running = false;
        Ok(Reply::SupplyAsked { ask })
    }

    pub fn answer(
        &mut self,
        ask: u64,
        offers: Vec<SupplyOffer>,
        commands: &[CommandInfo],
    ) -> Result<Reply, HostError> {
        check_supply_offers(&offers, commands).map_err(HostError::InvalidInput)?;
        if !self.asked.contains(&ask) {
            return Err(invalid("this plugin was not asked"));
        }
        if self.answers.contains_key(&ask) {
            return Err(invalid("already answered"));
        }
        self.answers.insert(ask, offers);
        Ok(Reply::Done)
    }

    /// `pressed`: an `on-ui` call runs.
    pub fn get(&mut self, ask: u64, offer: String, pressed: bool) -> Result<Reply, HostError> {
        if !pressed {
            return Err(HostError::NotAllowed);
        }
        let ids = self
            .offers
            .as_ref()
            .filter(|_| self.live == Some(ask))
            .ok_or_else(|| invalid("not the ask whose offers this plugin has"))?;
        if !ids.contains(&offer) {
            return Err(invalid("no such offer"));
        }
        if self.running {
            return Err(HostError::Busy);
        }
        self.running = true;
        self.gets.push((ask, offer));
        Ok(Reply::Done)
    }

    pub fn cancel(&mut self, ask: u64) -> Result<Reply, HostError> {
        if self.live != Some(ask) {
            return Err(invalid("not this plugin's ask"));
        }
        self.cancels.push(ask);
        if self.offers.is_none() {
            self.live = None;
        }
        Ok(Reply::Done)
    }

    /// A number for an ask of another plugin, which this one is now asked.
    pub fn put_to_it(&mut self) -> u64 {
        self.put += 1;
        let ask = OTHERS_ASKS + self.put;
        self.asked.insert(ask);
        ask
    }

    /// The number of the plugin's live ask.
    pub fn live(&self) -> Option<u64> {
        self.live
    }

    /// The test sends the plugin an event: what the engine would now know.
    pub fn told(&mut self, e: &SupplyEvent) {
        match e {
            SupplyEvent::Asked { ask, .. } => {
                self.asked.insert(*ask);
            }
            SupplyEvent::Offers { ask, offers, .. } => {
                if self.live == Some(*ask) {
                    self.offers = Some(offers.iter().map(|o| o.id.clone()).collect());
                }
            }
            SupplyEvent::Done | SupplyEvent::Stopped | SupplyEvent::Failed(_) => {
                self.running = false;
            }
            SupplyEvent::Progress { .. } => {}
        }
    }
}
