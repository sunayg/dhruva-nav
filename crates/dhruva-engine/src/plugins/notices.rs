// SPDX-License-Identifier: GPL-3.0-or-later

//! Notices a plugin raises for the person (spec §9.6, plan Task 11).
//!
//! A notice is plain text with a title, a level and a wish for a sound. The
//! engine decides what is shown and never lets one look like a Dhruva alarm:
//!
//! - the level is the protocol's [`Level`], which stops at Warning;
//! - the plugin's id and name travel with it, for the app to label;
//! - there is no way from here to the alarm, the anchor watch or the alarm
//!   sound: a notice is an event for the banner and nothing else.
//!
//! One notice a minute per plugin is shown. The ones in between wait: the
//! latest takes the place of the one waiting, and a count of the rest goes
//! with it (`folded`). This module only holds that state and the list of the
//! latest notices; the supervisor checks permissions, finds the plugin's name
//! and decides on the sound.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::time::Duration;

use dhruva_plugin_protocol::{Level, MAX_NOTICE_TEXT_CHARS, MAX_NOTICE_TITLE_CHARS, Notice};

use super::services::strip_text;
use super::{NoticeView, lock};

/// One shown per plugin in this time.
pub const SHOW_EVERY: Duration = Duration::from_secs(60);
/// Notices kept for a screen that opens late (spec §9.6, plan Task 11).
pub const KEEP: usize = 50;

/// The first `max` characters of `s` (never part of a character).
pub fn cut_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

/// A notice title as it is shown: plain text, at most 80 characters.
pub fn clean_title(s: &str) -> String {
    cut_chars(&strip_text(s), MAX_NOTICE_TITLE_CHARS)
}

/// A notice text as it is shown: plain text, at most 300 characters.
pub fn clean_text(s: &str) -> String {
    cut_chars(&strip_text(s), MAX_NOTICE_TEXT_CHARS)
}

/// A notice ready to show; the supervisor adds the name and the sound.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Show {
    pub plugin: String,
    pub title: String,
    pub text: String,
    pub level: Level,
    pub wants_sound: bool,
    pub folded: u32,
}

#[derive(Default)]
struct Gate {
    last: Option<Duration>,
    /// The latest notice since `last`, waiting for its turn.
    waiting: Option<Show>,
    /// Notices since `last` that will never be shown on their own.
    folded: u32,
}

#[derive(Default)]
struct Inner {
    next_id: u64,
    kept: VecDeque<NoticeView>,
    gates: BTreeMap<String, Gate>,
}

#[derive(Default)]
pub struct Notices {
    m: Mutex<Inner>,
}

impl Notices {
    /// A plugin raised `n` (the permission is checked already). Returns it
    /// if it is to be shown now, else holds it.
    pub(crate) fn raise(&self, plugin: &str, n: &Notice, now: Duration) -> Option<Show> {
        let mut show = Show {
            plugin: plugin.to_string(),
            title: clean_title(&n.title),
            text: clean_text(&n.text),
            level: n.level,
            wants_sound: n.sound,
            folded: 0,
        };
        let mut g = lock(&self.m);
        let gate = g.gates.entry(plugin.to_string()).or_default();
        if gate
            .last
            .is_none_or(|t| now.saturating_sub(t) >= SHOW_EVERY)
        {
            gate.last = Some(now);
            gate.waiting = None;
            show.folded = std::mem::take(&mut gate.folded);
            return Some(show);
        }
        // The one waiting is folded into this one.
        if gate.waiting.replace(show).is_some() {
            gate.folded = gate.folded.saturating_add(1);
        }
        None
    }

    /// A notice that was refused for its rate (more than 100 calls a second):
    /// it is counted with the ones folded, if one is waiting.
    pub(crate) fn fold_refused(&self, plugin: &str) {
        let mut g = lock(&self.m);
        if let Some(gate) = g.gates.get_mut(plugin)
            && gate.waiting.is_some()
        {
            gate.folded = gate.folded.saturating_add(1);
        }
    }

    /// Notices whose minute has passed.
    pub(crate) fn due(&self, now: Duration) -> Vec<Show> {
        let mut g = lock(&self.m);
        let mut out = Vec::new();
        for gate in g.gates.values_mut() {
            let ready = gate
                .last
                .is_some_and(|t| now.saturating_sub(t) >= SHOW_EVERY);
            if ready && let Some(mut s) = gate.waiting.take() {
                gate.last = Some(now);
                s.folded = std::mem::take(&mut gate.folded);
                out.push(s);
            }
        }
        out
    }

    /// When the next waiting notice may be shown.
    pub(crate) fn next_due(&self) -> Option<Duration> {
        lock(&self.m)
            .gates
            .values()
            .filter(|g| g.waiting.is_some())
            .filter_map(|g| g.last.map(|t| t + SHOW_EVERY))
            .min()
    }

    /// Give a notice its number, keep it among the latest and hand it back.
    pub(crate) fn publish(&self, make: impl FnOnce(u64) -> NoticeView) -> NoticeView {
        let mut g = lock(&self.m);
        g.next_id += 1;
        let view = make(g.next_id);
        g.kept.push_back(view.clone());
        while g.kept.len() > KEEP {
            g.kept.pop_front();
        }
        view
    }

    /// The latest notices, oldest first (at most [`KEEP`]).
    pub fn latest(&self) -> Vec<NoticeView> {
        lock(&self.m).kept.iter().cloned().collect()
    }

    /// What a plugin had waiting goes (it was turned off or removed).
    pub(crate) fn clear_plugin(&self, plugin: &str) {
        lock(&self.m).gates.remove(plugin);
    }
}
