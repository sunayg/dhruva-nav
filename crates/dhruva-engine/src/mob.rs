// SPDX-License-Identifier: GPL-3.0-or-later

//! The man-overboard (MOB) watch: a pure state machine, no store, no engine.
//! The engine feeds it presses, fixes and ticks, and shows its state.
//!
//! Safety first: a false alarm is better than a missed one. A press never
//! fails. A press with no usable position stays *pending* and is filled from
//! the next usable fix; the app never shows an old position as the mark.
//!
//! One clock only: the receive time `now` the caller passes in (system time),
//! as in the anchor watch. A fix's own GPS time is never used for timing. If
//! `now` steps backwards, every stored receive time is shifted back by the
//! same step, so elapsed times are kept and the timers keep running. A forward
//! step can raise a false `GpsLost` (loud, never silent).

use chrono::{DateTime, Duration, Utc};
use dhruva_core::{LatLon, bearing_deg, distance_nm};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::engine::{finite_pos, usable_for_nav as usable};
use crate::error::EngineError;
use crate::position::{FixSource, PositionFix};
use crate::signal::{Signal, SignalWatch};
use crate::variation::Variation;

/// A device fix older than this at the press is not used for the mark.
pub const MOB_FIX_MAX_AGE: Duration = Duration::seconds(30);
/// A pending mark is filled only by a fix within this time of its press.
pub const MOB_FILL_WINDOW: Duration = Duration::minutes(10);
/// Earlier positions kept after `move_mark`.
pub const MOB_HISTORY_MAX: usize = 10;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkOrigin {
    /// Made by a press; a fix may fill it in.
    #[default]
    Pressed,
    /// A pending mark whose position the user placed by hand.
    Placed,
}

/// The last fix known when a press found no usable one. Shown as "last
/// known position", never as the mark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastKnown {
    pub pos: LatLon,
    pub received_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobMark {
    pub id: Uuid,
    pub number: u32,
    #[serde(default)]
    pub origin: MarkOrigin,
    /// Receive clock.
    pub pressed_at: DateTime<Utc>,
    /// `None` while the position is pending.
    pub pos: Option<LatLon>,
    pub fix_time: Option<DateTime<Utc>>,
    pub fix_age_s: Option<f64>,
    pub accuracy_m: Option<f64>,
    pub filled_at: Option<DateTime<Utc>>,
    pub source: Option<FixSource>,
    pub last_known: Option<LastKnown>,
    /// Earlier positions after `move_mark`, oldest first, at most 10.
    pub history: Vec<LatLon>,
}

/// Marks saved earlier and marks pressed since, as one list: oldest press
/// first, a mark in both (same id) once (the live one), numbered 1, 2, ...
/// in that order.
pub(crate) fn merge_marks(stored: Vec<MobMark>, live: Vec<MobMark>) -> Vec<MobMark> {
    let live_ids: std::collections::HashSet<Uuid> = live.iter().map(|m| m.id).collect();
    let mut all: Vec<MobMark> = stored
        .into_iter()
        .filter(|m| !live_ids.contains(&m.id))
        .chain(live)
        .collect();
    all.sort_by_key(|m| m.pressed_at);
    for (i, m) in all.iter_mut().enumerate() {
        m.number = i as u32 + 1;
    }
    all
}

#[derive(Debug, Clone, PartialEq)]
pub enum MobCause {
    Press,
    GpsLost { since: DateTime<Utc> },
    PoorAccuracy { accuracy_m: f64 },
    StateLost,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CauseState {
    pub cause: MobCause,
    pub acknowledged: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Guidance {
    pub distance_nm: f64,
    /// True bearing from the boat to the target.
    pub bearing_deg: f64,
    /// Filled by the engine.
    pub var: Option<Variation>,
    /// Filled by the engine.
    pub bearing_mag_deg: Option<f64>,
    pub boat: LatLon,
    pub cog_deg: Option<f64>,
    pub sog_kn: Option<f64>,
    pub fix_received_at: DateTime<Utc>,
    pub source: FixSource,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MobActive {
    pub marks: Vec<MobMark>,
    pub target: Option<Uuid>,
    pub guidance: Option<Guidance>,
    pub causes: Vec<CauseState>,
    /// True while any cause is not acknowledged.
    pub sounding: bool,
    pub elapsed_s: i64,
    /// Counts the engine's one-second MOB ticks. Filled by the engine; a
    /// user action (press, silence, move) carries the current value
    /// unchanged, so only a tick moves it on.
    pub tick_seq: u64,
    // Filled by the engine; always default here.
    pub save_error: Option<String>,
    pub restored: bool,
    pub simulator_note: bool,
    pub suspended_route: Option<String>,
}

// Built once a second and sent on; boxing would only add noise for callers.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum MobState {
    Inactive,
    Active(MobActive),
}

/// What the engine knows at the moment of a press.
#[derive(Debug, Clone, PartialEq)]
pub struct PressContext {
    /// Newest device fix and the time it was received.
    pub device: Option<(PositionFix, DateTime<Utc>)>,
    /// Only while the simulator runs and no device fix has come since it started.
    pub sim: Option<PositionFix>,
    pub last_known: Option<LastKnown>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedMob {
    pub version: u32,
    pub marks: Vec<MobMark>,
    pub target: Option<Uuid>,
    pub silenced: bool,
}

#[derive(Debug, Clone)]
pub struct MobWatch {
    active: bool,
    marks: Vec<MobMark>,
    target: Option<Uuid>,
    causes: Vec<CauseState>,
    signal: Option<SignalWatch>,
    /// Receive time of the latest call (re-based on a backward step).
    clock: DateTime<Utc>,
    /// Newest usable fix on the MOB path, and when it was received.
    latest: Option<(PositionFix, DateTime<Utc>)>,
}

impl Default for MobWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl MobWatch {
    /// Inactive.
    pub fn new() -> Self {
        Self {
            active: false,
            marks: Vec::new(),
            target: None,
            causes: Vec::new(),
            signal: None,
            clock: DateTime::<Utc>::UNIX_EPOCH,
            latest: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Replace the marks (the engine merges marks saved earlier with the
    /// live ones). The target stays if it is still there.
    pub(crate) fn replace_marks(&mut self, marks: Vec<MobMark>) {
        self.marks = marks;
        if self
            .target
            .is_none_or(|t| !self.marks.iter().any(|m| m.id == t))
        {
            self.target = self.marks.last().map(|m| m.id);
        }
    }

    pub(crate) fn has_marks(&self) -> bool {
        !self.marks.is_empty()
    }

    /// Marks still waiting for a position.
    pub(crate) fn pending_count(&self) -> usize {
        self.marks.iter().filter(|m| m.pos.is_none()).count()
    }

    /// Never fails. Returns the id of the new mark.
    pub fn press(&mut self, now: DateTime<Utc>, ctx: PressContext) -> Uuid {
        if self.active {
            self.advance(now);
        } else {
            self.active = true;
            self.clock = now;
            self.signal = Some(SignalWatch::start(now));
        }
        let id = Uuid::new_v4();
        let number = self.marks.iter().map(|m| m.number).max().unwrap_or(0) + 1;
        let mut mark = MobMark {
            id,
            number,
            origin: MarkOrigin::Pressed,
            pressed_at: now,
            pos: None,
            fix_time: None,
            fix_age_s: None,
            accuracy_m: None,
            filled_at: None,
            source: None,
            last_known: ctx.last_known.filter(|lk| finite_pos(lk.pos)),
            history: Vec::new(),
        };
        // A fresh usable device fix first, then the simulator, else pending.
        let device = ctx.device.and_then(|(fix, received_at)| {
            // A negative age (the clock stepped back) counts as fresh.
            let age = (now - received_at).max(Duration::zero());
            (usable(&fix) && age <= MOB_FIX_MAX_AGE).then_some((fix, age))
        });
        if let Some((fix, age)) = device {
            let age_s = age.num_milliseconds() as f64 / 1000.0;
            Self::fill(&mut mark, &fix, now, age_s);
        } else if let Some(fix) = ctx.sim.filter(usable) {
            Self::fill(&mut mark, &fix, now, 0.0);
        }
        self.marks.push(mark);
        self.target = Some(id);
        // A second press sounds again.
        match self.causes.iter_mut().find(|c| c.cause == MobCause::Press) {
            Some(c) => c.acknowledged = false,
            None => self.causes.push(CauseState {
                cause: MobCause::Press,
                acknowledged: false,
            }),
        }
        self.update_causes();
        id
    }

    pub fn on_fix(&mut self, fix: &PositionFix, now: DateTime<Utc>) {
        if !self.active {
            return;
        }
        self.advance(now);
        let good = usable(fix);
        if let Some(signal) = &mut self.signal {
            signal.on_fix(good, fix.accuracy_m, now);
        }
        if good {
            self.latest = Some((fix.clone(), now));
            for m in &mut self.marks {
                // A clock before the press (a restore after a reboot) means the
                // time since the press is unknown: stay pending.
                let since = now - m.pressed_at;
                if m.pos.is_none() && since >= Duration::zero() && since <= MOB_FILL_WINDOW {
                    Self::fill(m, fix, now, 0.0);
                }
            }
        }
        self.update_causes();
    }

    pub fn on_tick(&mut self, now: DateTime<Utc>) {
        if !self.active {
            return;
        }
        self.advance(now);
        self.update_causes();
    }

    /// Acknowledges every cause raised now. Not a clear.
    pub fn silence(&mut self) {
        for c in &mut self.causes {
            c.acknowledged = true;
        }
    }

    pub fn set_target(&mut self, id: Uuid) -> Result<(), EngineError> {
        if !self.marks.iter().any(|m| m.id == id) {
            return Err(EngineError::NotFound);
        }
        self.target = Some(id);
        Ok(())
    }

    pub fn move_mark(
        &mut self,
        id: Uuid,
        to: LatLon,
        now: DateTime<Utc>,
    ) -> Result<(), EngineError> {
        if !finite_pos(to) {
            return Err(EngineError::InvalidInput(
                "mark position is not a finite number".into(),
            ));
        }
        if !self.marks.iter().any(|m| m.id == id) {
            return Err(EngineError::NotFound);
        }
        self.advance(now);
        let m = self
            .marks
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or(EngineError::NotFound)?;
        match m.pos {
            Some(old) => {
                m.history.push(old);
                if m.history.len() > MOB_HISTORY_MAX {
                    let extra = m.history.len() - MOB_HISTORY_MAX;
                    m.history.drain(..extra);
                }
            }
            None => {
                m.filled_at = Some(now);
                m.origin = MarkOrigin::Placed;
            }
        }
        m.pos = Some(to);
        Ok(())
    }

    /// Take back the last move of mark `id`. With a history, the last old
    /// position returns. A mark first placed by hand goes back to pending,
    /// its fill window still counted from the press. With neither,
    /// `InvalidInput`.
    pub fn undo_move(&mut self, id: Uuid, now: DateTime<Utc>) -> Result<(), EngineError> {
        let can_undo = self
            .marks
            .iter()
            .find(|m| m.id == id)
            .map(|m| !m.history.is_empty() || (m.origin == MarkOrigin::Placed && m.pos.is_some()))
            .ok_or(EngineError::NotFound)?;
        if !can_undo {
            return Err(EngineError::InvalidInput(
                "there is no move to take back".into(),
            ));
        }
        self.advance(now);
        let m = self
            .marks
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or(EngineError::NotFound)?;
        match m.history.pop() {
            Some(old) => m.pos = Some(old),
            None => {
                m.pos = None;
                m.filled_at = None;
                m.origin = MarkOrigin::Pressed;
            }
        }
        Ok(())
    }

    pub fn state(&self) -> MobState {
        if !self.active {
            return MobState::Inactive;
        }
        let target = self
            .target
            .and_then(|id| self.marks.iter().find(|m| m.id == id));
        let elapsed_s = target
            .map(|m| (self.clock - m.pressed_at).num_seconds().max(0))
            .unwrap_or(0);
        let guidance = target.and_then(|m| m.pos).and_then(|to| {
            let (fix, received_at) = self.latest.as_ref()?;
            Some(Guidance {
                distance_nm: distance_nm(fix.pos, to),
                bearing_deg: bearing_deg(fix.pos, to),
                var: None,
                bearing_mag_deg: None,
                boat: fix.pos,
                cog_deg: fix.cog_deg,
                sog_kn: fix.sog_kn,
                fix_received_at: *received_at,
                source: fix.source,
            })
        });
        MobState::Active(MobActive {
            marks: self.marks.clone(),
            target: self.target,
            guidance,
            causes: self.causes.clone(),
            sounding: self.causes.iter().any(|c| !c.acknowledged),
            elapsed_s,
            tick_seq: 0,
            save_error: None,
            restored: false,
            simulator_note: false,
            suspended_route: None,
        })
    }

    pub fn saved(&self) -> SavedMob {
        SavedMob {
            version: 1,
            marks: self.marks.clone(),
            target: self.target,
            silenced: self
                .causes
                .iter()
                .any(|c| c.cause == MobCause::Press && c.acknowledged),
        }
    }

    /// Press raised (acknowledged if it was silenced); timers start at `now`.
    pub fn restore(s: SavedMob, now: DateTime<Utc>) -> Self {
        let target = s
            .target
            .filter(|id| s.marks.iter().any(|m| m.id == *id))
            .or_else(|| s.marks.last().map(|m| m.id));
        Self {
            active: true,
            marks: s.marks,
            target,
            causes: vec![CauseState {
                cause: MobCause::Press,
                acknowledged: s.silenced,
            }],
            signal: Some(SignalWatch::start(now)),
            clock: now,
            latest: None,
        }
    }

    /// Active with no marks and `StateLost` raised: the saved MOB was unreadable.
    pub fn state_lost(now: DateTime<Utc>) -> Self {
        Self {
            active: true,
            marks: Vec::new(),
            target: None,
            causes: vec![CauseState {
                cause: MobCause::StateLost,
                acknowledged: false,
            }],
            signal: Some(SignalWatch::start(now)),
            clock: now,
            latest: None,
        }
    }

    /// Give a mark its position from `fix`.
    fn fill(m: &mut MobMark, fix: &PositionFix, now: DateTime<Utc>, age_s: f64) {
        m.pos = Some(fix.pos);
        m.fix_time = Some(fix.time);
        m.fix_age_s = Some(age_s);
        m.accuracy_m = fix.accuracy_m;
        m.filled_at = Some(now);
        m.source = Some(fix.source);
    }

    /// Move the clock to `now`. On a backward step every stored receive
    /// time moves back by the step, so elapsed durations are unchanged.
    fn advance(&mut self, now: DateTime<Utc>) {
        let step = match &mut self.signal {
            Some(signal) => signal.advance(now),
            None => None,
        };
        if let Some(step) = step {
            for m in &mut self.marks {
                m.pressed_at -= step;
                m.filled_at = m.filled_at.map(|t| t - step);
                if let Some(lk) = &mut m.last_known {
                    lk.received_at -= step;
                }
            }
            if let Some((_, received_at)) = &mut self.latest {
                *received_at -= step;
            }
        }
        self.clock = now;
    }

    /// Raise, update or remove the GPS-lost and poor-accuracy causes.
    fn update_causes(&mut self) {
        let signal = match &self.signal {
            Some(s) => s.evaluate(),
            None => return,
        };
        let (lost, poor) = match signal {
            Signal::Ok => (None, None),
            Signal::GpsLost { since } => (Some(MobCause::GpsLost { since }), None),
            Signal::PoorAccuracy { accuracy_m } => {
                (None, Some(MobCause::PoorAccuracy { accuracy_m }))
            }
        };
        self.set_cause(|c| matches!(c, MobCause::GpsLost { .. }), lost);
        self.set_cause(|c| matches!(c, MobCause::PoorAccuracy { .. }), poor);
    }

    fn set_cause(&mut self, is_kind: impl Fn(&MobCause) -> bool, new: Option<MobCause>) {
        let existing = self.causes.iter().position(|c| is_kind(&c.cause));
        match (existing, new) {
            (Some(i), Some(cause)) => self.causes[i].cause = cause,
            (None, Some(cause)) => self.causes.push(CauseState {
                cause,
                acknowledged: false,
            }),
            (Some(i), None) => {
                self.causes.remove(i);
            }
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 21, 10, 0, 0).unwrap()
    }
    fn at(s: i64) -> DateTime<Utc> {
        t0() + Duration::seconds(s)
    }
    fn pos(n: f64) -> LatLon {
        LatLon {
            lat: 50.0 + n * 0.001,
            lon: -1.0,
        }
    }
    fn fx(n: f64, acc: Option<f64>, source: FixSource) -> PositionFix {
        PositionFix {
            pos: pos(n),
            sog_kn: Some(3.0),
            cog_deg: Some(90.0),
            accuracy_m: acc,
            time: t0(),
            source,
        }
    }
    fn dev(n: f64) -> PositionFix {
        fx(n, Some(5.0), FixSource::Device)
    }
    fn no_ctx() -> PressContext {
        PressContext {
            device: None,
            sim: None,
            last_known: None,
        }
    }
    fn dev_ctx(n: f64, received: i64) -> PressContext {
        PressContext {
            device: Some((dev(n), at(received))),
            sim: None,
            last_known: None,
        }
    }
    fn active(w: &MobWatch) -> MobActive {
        match w.state() {
            MobState::Active(a) => a,
            MobState::Inactive => panic!("inactive"),
        }
    }
    fn mark(w: &MobWatch, id: Uuid) -> MobMark {
        active(w)
            .marks
            .into_iter()
            .find(|m| m.id == id)
            .expect("mark")
    }
    fn has(a: &MobActive, f: impl Fn(&MobCause) -> bool) -> Option<bool> {
        a.causes
            .iter()
            .find(|c| f(&c.cause))
            .map(|c| c.acknowledged)
    }
    fn is_gps_lost(c: &MobCause) -> bool {
        matches!(c, MobCause::GpsLost { .. })
    }
    fn is_poor(c: &MobCause) -> bool {
        matches!(c, MobCause::PoorAccuracy { .. })
    }
    fn is_press(c: &MobCause) -> bool {
        matches!(c, MobCause::Press)
    }

    #[test]
    fn new_is_inactive() {
        let mut w = MobWatch::new();
        assert!(!w.is_active());
        assert_eq!(w.state(), MobState::Inactive);
        // Fixes and ticks on an inactive watch do nothing and do not panic.
        w.on_fix(&dev(0.0), at(1));
        w.on_tick(at(100));
        w.silence();
        assert_eq!(w.state(), MobState::Inactive);
        assert!(matches!(
            w.set_target(Uuid::new_v4()),
            Err(EngineError::NotFound)
        ));
    }

    #[test]
    fn press_with_no_fix_is_pending_then_filled_by_next_good_fix() {
        let mut w = MobWatch::new();
        let lk = LastKnown {
            pos: pos(9.0),
            received_at: at(-360),
        };
        let id = w.press(
            at(0),
            PressContext {
                last_known: Some(lk.clone()),
                ..no_ctx()
            },
        );
        assert!(w.is_active());
        let m = mark(&w, id);
        assert_eq!(m.number, 1);
        assert_eq!(m.pos, None);
        assert_eq!(m.filled_at, None);
        assert_eq!(m.last_known, Some(lk.clone()));
        let a = active(&w);
        assert_eq!(a.target, Some(id));
        assert!(a.guidance.is_none(), "no position, no guidance");
        assert!(a.sounding);

        w.on_fix(&dev(1.0), at(5));
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(1.0)));
        assert_eq!(m.filled_at, Some(at(5)));
        assert_eq!(m.source, Some(FixSource::Device));
        assert_eq!(m.accuracy_m, Some(5.0));
        assert_eq!(m.fix_time, Some(t0()));
        assert_eq!(m.fix_age_s, Some(0.0));
        assert_eq!(m.pressed_at, at(0));
        // last_known stays on the mark, apart from the position.
        assert_eq!(m.last_known, Some(lk));
        let g = active(&w).guidance.expect("guidance");
        assert_eq!(g.boat, pos(1.0));
        assert_eq!(g.distance_nm, 0.0);
    }

    #[test]
    fn second_press_while_pending_fills_both() {
        let mut w = MobWatch::new();
        let a = w.press(at(0), no_ctx());
        let b = w.press(at(4), no_ctx());
        w.on_fix(&dev(1.0), at(6));
        assert_eq!(mark(&w, a).pos, Some(pos(1.0)));
        assert_eq!(mark(&w, b).pos, Some(pos(1.0)));
        assert_eq!(mark(&w, b).filled_at, Some(at(6)));
    }

    #[test]
    fn poor_first_fix_does_not_fill() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.on_fix(&fx(1.0, Some(150.0), FixSource::Device), at(5));
        assert_eq!(mark(&w, id).pos, None);
        assert!(active(&w).guidance.is_none());
        // NaN accuracy is not usable either.
        w.on_fix(&fx(1.0, Some(f64::NAN), FixSource::Device), at(6));
        assert_eq!(mark(&w, id).pos, None);
        w.on_fix(&dev(2.0), at(8));
        assert_eq!(mark(&w, id).pos, Some(pos(2.0)));
        assert_eq!(mark(&w, id).filled_at, Some(at(8)));
    }

    #[test]
    fn non_finite_position_is_not_usable() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        let mut bad = dev(1.0);
        bad.pos.lat = f64::NAN;
        w.on_fix(&bad, at(5));
        bad.pos = LatLon {
            lat: 50.0,
            lon: f64::INFINITY,
        };
        w.on_fix(&bad, at(6));
        assert_eq!(mark(&w, id).pos, None);
        assert!(active(&w).guidance.is_none());
    }

    #[test]
    fn good_fix_after_10_minutes_does_not_fill() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.on_fix(&dev(1.0), at(601));
        assert_eq!(mark(&w, id).pos, None);
        assert_eq!(mark(&w, id).filled_at, None);
        assert!(active(&w).guidance.is_none());
        // Exactly 10 minutes still fills.
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.on_fix(&dev(1.0), at(600));
        assert_eq!(mark(&w, id).pos, Some(pos(1.0)));
    }

    #[test]
    fn stale_device_fix_is_pending_with_last_known_kept_apart() {
        let mut w = MobWatch::new();
        let lk = LastKnown {
            pos: pos(3.0),
            received_at: at(-31),
        };
        let id = w.press(
            at(0),
            PressContext {
                device: Some((dev(3.0), at(-31))), // 31 s old
                sim: None,
                last_known: Some(lk.clone()),
            },
        );
        let m = mark(&w, id);
        assert_eq!(m.pos, None);
        assert_eq!(m.last_known, Some(lk));
        // 30 s exactly is still fresh.
        let mut w = MobWatch::new();
        let id = w.press(at(0), dev_ctx(3.0, -30));
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(3.0)));
        assert_eq!(m.filled_at, Some(at(0)));
        assert_eq!(m.fix_age_s, Some(30.0));
    }

    #[test]
    fn fresh_device_fix_at_press_is_used_with_its_details() {
        let mut w = MobWatch::new();
        let id = w.press(at(10), dev_ctx(2.0, 7));
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(2.0)));
        assert_eq!(m.source, Some(FixSource::Device));
        assert_eq!(m.fix_age_s, Some(3.0));
        assert_eq!(m.fix_time, Some(t0()));
        assert_eq!(m.accuracy_m, Some(5.0));
        assert_eq!(m.filled_at, Some(at(10)));
    }

    #[test]
    fn device_fix_received_in_the_future_counts_as_fresh() {
        let mut w = MobWatch::new();
        let id = w.press(at(10), dev_ctx(2.0, 500)); // clock stepped back
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(2.0)));
        assert_eq!(m.fix_age_s, Some(0.0));
    }

    #[test]
    fn poor_fresh_device_fix_is_not_used() {
        let mut w = MobWatch::new();
        let id = w.press(
            at(0),
            PressContext {
                device: Some((fx(1.0, Some(150.0), FixSource::Device), at(-1))),
                sim: None,
                last_known: None,
            },
        );
        assert_eq!(mark(&w, id).pos, None);
    }

    #[test]
    fn device_fix_beats_simulator() {
        let mut w = MobWatch::new();
        let id = w.press(
            at(0),
            PressContext {
                device: Some((dev(1.0), at(-2))),
                sim: Some(fx(9.0, None, FixSource::Simulator)),
                last_known: None,
            },
        );
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(1.0)));
        assert_eq!(m.source, Some(FixSource::Device));
    }

    #[test]
    fn simulator_used_only_when_no_device_fix() {
        for device in [
            None,
            Some((dev(1.0), at(-31))),
            Some((fx(1.0, Some(150.0), FixSource::Device), at(-1))),
        ] {
            let mut w = MobWatch::new();
            let id = w.press(
                at(0),
                PressContext {
                    device,
                    sim: Some(fx(9.0, None, FixSource::Simulator)),
                    last_known: None,
                },
            );
            let m = mark(&w, id);
            assert_eq!(m.pos, Some(pos(9.0)));
            assert_eq!(m.source, Some(FixSource::Simulator));
            assert_eq!(m.filled_at, Some(at(0)));
        }
        // A simulator fix that is not usable leaves the mark pending.
        let mut w = MobWatch::new();
        let mut bad = fx(9.0, None, FixSource::Simulator);
        bad.pos.lat = f64::NAN;
        let id = w.press(
            at(0),
            PressContext {
                device: None,
                sim: Some(bad),
                last_known: None,
            },
        );
        assert_eq!(mark(&w, id).pos, None);
    }

    #[test]
    fn gps_lost_after_30s_sounds_again_after_silence() {
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.on_fix(&dev(0.0), at(1));
        w.silence();
        assert!(!active(&w).sounding);
        w.on_tick(at(30));
        assert!(!active(&w).sounding, "29 s since the last fix");
        w.on_tick(at(31));
        let a = active(&w);
        assert!(a.sounding);
        assert_eq!(has(&a, is_gps_lost), Some(false));
        assert_eq!(has(&a, is_press), Some(true));
        assert!(matches!(
            a.causes.last().unwrap().cause,
            MobCause::GpsLost { since } if since == at(1)
        ));
    }

    #[test]
    fn poor_accuracy_after_silence_sounds_again() {
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.silence();
        for s in [5, 15, 25] {
            w.on_fix(&fx(0.0, Some(150.0), FixSource::Device), at(s));
            assert!(!active(&w).sounding, "t={s}");
        }
        w.on_fix(&fx(0.0, Some(150.0), FixSource::Device), at(35));
        let a = active(&w);
        assert!(a.sounding);
        assert_eq!(has(&a, is_poor), Some(false));
        assert!(
            a.causes
                .iter()
                .any(|c| c.cause == MobCause::PoorAccuracy { accuracy_m: 150.0 })
        );
        assert_eq!(has(&a, is_gps_lost), None);
    }

    #[test]
    fn good_fix_clears_gps_lost_without_hold() {
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.silence();
        w.on_tick(at(31));
        assert_eq!(has(&active(&w), is_gps_lost), Some(false));
        w.on_fix(&dev(0.0), at(32));
        let a = active(&w);
        assert_eq!(has(&a, is_gps_lost), None);
        assert!(!a.sounding, "Press is still silenced");
        // Lost again: it comes back unacknowledged.
        w.silence();
        w.on_tick(at(70));
        assert_eq!(has(&active(&w), is_gps_lost), Some(false));
        assert!(active(&w).sounding);
    }

    #[test]
    fn silencing_a_cause_keeps_it_acknowledged_while_it_lasts() {
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.on_tick(at(31));
        w.silence();
        w.on_tick(at(40));
        let a = active(&w);
        assert_eq!(has(&a, is_gps_lost), Some(true));
        assert!(matches!(
            a.causes.iter().find(|c| is_gps_lost(&c.cause)).unwrap().cause,
            MobCause::GpsLost { since } if since == at(0)
        ));
        assert!(!a.sounding);
    }

    #[test]
    fn second_press_sounds_again_and_targets_newest() {
        let mut w = MobWatch::new();
        let first = w.press(at(0), dev_ctx(0.0, 0));
        w.on_fix(&dev(0.0), at(1));
        w.silence();
        assert!(!active(&w).sounding);
        let second = w.press(at(5), dev_ctx(1.0, 4));
        assert_ne!(first, second);
        let a = active(&w);
        assert_eq!(a.marks.len(), 2);
        assert_eq!(a.marks[1].number, 2);
        assert_eq!(a.marks[1].id, second);
        assert_eq!(a.target, Some(second));
        assert!(a.sounding);
        assert_eq!(has(&a, is_press), Some(false));
        assert_eq!(a.causes.iter().filter(|c| is_press(&c.cause)).count(), 1);
        // The timers did not restart: still GpsLost 30 s after the last fix.
        w.on_tick(at(31));
        assert_eq!(has(&active(&w), is_gps_lost), Some(false));
    }

    #[test]
    fn silence_is_not_clear() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), dev_ctx(0.0, 0));
        w.on_fix(&dev(2.0), at(1));
        w.silence();
        assert!(w.is_active());
        let a = active(&w);
        assert!(!a.sounding);
        assert_eq!(a.marks.len(), 1);
        assert_eq!(a.target, Some(id));
        assert!(a.guidance.is_some());
    }

    #[test]
    fn set_target_switches_guidance() {
        let mut w = MobWatch::new();
        let first = w.press(at(0), dev_ctx(0.0, 0));
        let second = w.press(at(2), dev_ctx(1.0, 2));
        w.on_fix(&dev(3.0), at(3));
        let g2 = active(&w).guidance.unwrap();
        assert_eq!(g2.distance_nm, distance_nm(pos(3.0), pos(1.0)));
        assert_eq!(g2.bearing_deg, bearing_deg(pos(3.0), pos(1.0)));
        w.set_target(first).unwrap();
        let a = active(&w);
        assert_eq!(a.target, Some(first));
        let g1 = a.guidance.unwrap();
        assert_eq!(g1.distance_nm, distance_nm(pos(3.0), pos(0.0)));
        assert_eq!(g1.bearing_deg, bearing_deg(pos(3.0), pos(0.0)));
        assert_eq!(g1.boat, pos(3.0));
        assert_eq!(g1.cog_deg, Some(90.0));
        assert_eq!(g1.sog_kn, Some(3.0));
        assert_eq!(g1.fix_received_at, at(3));
        assert_eq!(g1.source, FixSource::Device);
        assert_eq!(g1.var, None);
        assert_eq!(g1.bearing_mag_deg, None);
        w.set_target(second).unwrap();
        assert_eq!(active(&w).guidance.unwrap(), g2);
    }

    #[test]
    fn guidance_waits_for_a_fix_after_the_watch_started() {
        // A fresh device fix gave the mark its position, but guidance comes
        // only from fixes the watch itself has received.
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(1.0, 0));
        assert!(active(&w).guidance.is_none());
        // A poor fix is not a guidance fix.
        w.on_fix(&fx(2.0, Some(150.0), FixSource::Device), at(1));
        assert!(active(&w).guidance.is_none());
        w.on_fix(&dev(2.0), at(2));
        assert!(active(&w).guidance.is_some());
    }

    #[test]
    fn simulator_fix_on_mob_path_keeps_its_source_in_guidance() {
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.on_fix(&fx(1.0, None, FixSource::Simulator), at(1));
        assert_eq!(active(&w).guidance.unwrap().source, FixSource::Simulator);
    }

    #[test]
    fn set_target_unknown_is_not_found() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        assert!(matches!(
            w.set_target(Uuid::new_v4()),
            Err(EngineError::NotFound)
        ));
        assert_eq!(active(&w).target, Some(id));
    }

    #[test]
    fn move_mark_keeps_history_max_10() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), dev_ctx(0.0, 0));
        for i in 1..=12 {
            w.move_mark(id, pos(i as f64), at(i)).unwrap();
        }
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(12.0)));
        let want: Vec<LatLon> = (2..=11).map(|i| pos(i as f64)).collect();
        assert_eq!(m.history, want);
        assert_eq!(m.source, Some(FixSource::Device));
    }

    #[test]
    fn move_pending_mark_sets_position_and_filled_at() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.move_mark(id, pos(4.0), at(20)).unwrap();
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(4.0)));
        assert_eq!(m.filled_at, Some(at(20)));
        assert!(m.history.is_empty());
        assert_eq!(m.source, None);
        // A later fix does not overwrite a mark that is no longer pending.
        w.on_fix(&dev(7.0), at(30));
        assert_eq!(mark(&w, id).pos, Some(pos(4.0)));
    }

    #[test]
    fn placed_pending_mark_is_marked_placed_and_survives_restore() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        assert_eq!(mark(&w, id).origin, MarkOrigin::Pressed);
        w.move_mark(id, pos(4.0), at(20)).unwrap();
        assert_eq!(mark(&w, id).origin, MarkOrigin::Placed);
        // Through the saved file and back.
        let json = serde_json::to_string(&w.saved()).unwrap();
        let back: SavedMob = serde_json::from_str(&json).unwrap();
        let r = MobWatch::restore(back, at(30));
        assert_eq!(mark(&r, id).origin, MarkOrigin::Placed);
        assert_eq!(mark(&r, id).pos, Some(pos(4.0)));
    }

    #[test]
    fn moving_a_drawn_mark_keeps_its_origin() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), dev_ctx(0.0, 0));
        w.move_mark(id, pos(4.0), at(20)).unwrap();
        assert_eq!(mark(&w, id).origin, MarkOrigin::Pressed);
    }

    #[test]
    fn move_mark_unknown_is_not_found() {
        let mut w = MobWatch::new();
        w.press(at(0), no_ctx());
        assert!(matches!(
            w.move_mark(Uuid::new_v4(), pos(1.0), at(1)),
            Err(EngineError::NotFound)
        ));
    }

    #[test]
    fn move_mark_rejects_nan() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), dev_ctx(0.0, 0));
        let before = mark(&w, id);
        for bad in [
            LatLon {
                lat: f64::NAN,
                lon: 0.0,
            },
            LatLon {
                lat: 0.0,
                lon: f64::INFINITY,
            },
        ] {
            assert!(matches!(
                w.move_mark(id, bad, at(1)),
                Err(EngineError::InvalidInput(_))
            ));
        }
        assert_eq!(mark(&w, id), before);
    }

    #[test]
    fn clock_step_back_keeps_elapsed_and_alarms() {
        let hour = Duration::hours(1);
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.on_fix(&dev(0.0), at(1));
        w.on_tick(at(20));
        assert_eq!(active(&w).elapsed_s, 20);
        w.silence();
        // The clock steps back an hour (and 5 s): the step counts as 0 s.
        w.on_tick(at(25) - hour);
        let a = active(&w);
        assert_eq!(a.elapsed_s, 20);
        assert!(!a.sounding);
        w.on_tick(at(35) - hour);
        let a = active(&w);
        assert_eq!(a.elapsed_s, 30);
        assert!(!a.sounding, "29 s since the last fix");
        w.on_tick(at(36) - hour);
        let a = active(&w);
        assert_eq!(a.elapsed_s, 31);
        assert!(a.sounding);
        assert_eq!(has(&a, is_gps_lost), Some(false));
        // The marks' times moved with the clock.
        assert_eq!(a.marks[0].pressed_at, at(5) - hour);
    }

    #[test]
    fn clock_step_back_shifts_pending_fill_window_and_guidance_fix_time() {
        let hour = Duration::hours(1);
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.on_fix(&dev(1.0), at(5));
        let fixed = mark(&w, id).filled_at.unwrap();
        w.on_tick(at(10) - hour);
        let m = mark(&w, id);
        assert!(m.filled_at.unwrap() < fixed, "filled_at moved back");
        let g = active(&w).guidance.unwrap();
        assert!(g.fix_received_at <= at(10) - hour);
        // A pending mark still fills after the step if inside 10 min of its press.
        let mut w = MobWatch::new();
        let id = w.press(at(100), no_ctx());
        w.on_tick(at(110));
        w.on_fix(&dev(1.0), at(120) - hour);
        assert_eq!(mark(&w, id).pos, Some(pos(1.0)));
    }

    #[test]
    fn clock_step_forward_raises_gps_lost_not_silence() {
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.on_fix(&dev(0.0), at(1));
        w.silence();
        w.on_tick(at(1 + 3600));
        let a = active(&w);
        assert!(a.sounding);
        assert_eq!(has(&a, is_gps_lost), Some(false));
    }

    #[test]
    fn elapsed_never_negative() {
        let w = MobWatch::restore(
            SavedMob {
                version: 1,
                marks: vec![MobMark {
                    id: Uuid::new_v4(),
                    number: 1,
                    origin: MarkOrigin::Pressed,
                    pressed_at: at(100),
                    pos: Some(pos(0.0)),
                    fix_time: None,
                    fix_age_s: None,
                    accuracy_m: None,
                    filled_at: Some(at(100)),
                    source: Some(FixSource::Device),
                    last_known: None,
                    history: vec![],
                }],
                target: None,
                silenced: false,
            },
            at(50), // before the press
        );
        assert_eq!(active(&w).elapsed_s, 0);
        // And forward as usual.
        let mut w = w;
        w.on_tick(at(160));
        assert_eq!(active(&w).elapsed_s, 60);
    }

    #[test]
    fn elapsed_counts_whole_seconds_from_the_target() {
        let mut w = MobWatch::new();
        w.press(at(0), no_ctx());
        let second = w.press(at(10), no_ctx());
        w.on_tick(at(10) + Duration::milliseconds(2900));
        let a = active(&w);
        assert_eq!(a.target, Some(second));
        assert_eq!(a.elapsed_s, 2);
    }

    fn saved_one(silenced: bool) -> SavedMob {
        let mut w = MobWatch::new();
        w.press(at(0), dev_ctx(0.0, 0));
        w.on_fix(&dev(0.0), at(1));
        if silenced {
            w.silence();
        }
        w.saved()
    }

    #[test]
    fn restore_silenced_is_quiet_restore_unsilenced_sounds() {
        let quiet = MobWatch::restore(saved_one(true), at(1000));
        let a = active(&quiet);
        assert!(!a.sounding);
        assert_eq!(has(&a, is_press), Some(true));
        assert!(!a.restored, "the engine sets `restored`");

        let loud = MobWatch::restore(saved_one(false), at(1000));
        let a = active(&loud);
        assert!(a.sounding);
        assert_eq!(has(&a, is_press), Some(false));
        assert_eq!(a.marks.len(), 1);
        assert!(a.guidance.is_none(), "no fix since the restore");
        assert_eq!(a.elapsed_s, 1000);
    }

    #[test]
    fn restore_starts_the_signal_timers_at_now() {
        let mut w = MobWatch::restore(saved_one(true), at(1000));
        w.on_tick(at(1029));
        assert_eq!(has(&active(&w), is_gps_lost), None);
        w.on_tick(at(1030));
        let a = active(&w);
        assert_eq!(has(&a, is_gps_lost), Some(false));
        assert!(a.sounding);
    }

    #[test]
    fn restore_keeps_the_saved_target_and_numbering() {
        let mut w = MobWatch::new();
        let first = w.press(at(0), no_ctx());
        w.press(at(1), no_ctx());
        w.set_target(first).unwrap();
        let mut r = MobWatch::restore(w.saved(), at(5));
        assert_eq!(active(&r).target, Some(first));
        r.press(at(6), no_ctx());
        assert_eq!(active(&r).marks[2].number, 3);
    }

    #[test]
    fn state_lost_sounds_and_has_no_marks() {
        let mut w = MobWatch::state_lost(at(0));
        assert!(w.is_active());
        let a = active(&w);
        assert!(a.marks.is_empty());
        assert_eq!(a.target, None);
        assert!(a.guidance.is_none());
        assert_eq!(a.elapsed_s, 0);
        assert!(a.sounding);
        assert_eq!(
            a.causes,
            vec![CauseState {
                cause: MobCause::StateLost,
                acknowledged: false
            }]
        );
        w.silence();
        assert!(!active(&w).sounding);
        // Only clear removes StateLost.
        w.on_fix(&dev(0.0), at(5));
        assert_eq!(
            active(&w).causes,
            vec![CauseState {
                cause: MobCause::StateLost,
                acknowledged: true
            }]
        );
        // Signal timers run too.
        w.on_tick(at(40));
        assert!(active(&w).sounding);
        // A press still works and adds its mark.
        let id = w.press(at(41), dev_ctx(0.0, 40));
        assert_eq!(mark(&w, id).number, 1);
        assert!(
            active(&w)
                .causes
                .iter()
                .any(|c| c.cause == MobCause::StateLost)
        );
    }

    #[test]
    fn engine_filled_fields_stay_default() {
        let mut w = MobWatch::new();
        w.press(at(0), no_ctx());
        let a = active(&w);
        assert_eq!(a.save_error, None);
        assert!(!a.restored);
        assert!(!a.simulator_note);
        assert_eq!(a.suspended_route, None);
    }

    #[test]
    fn saved_round_trips_through_json() {
        let mut w = MobWatch::new();
        w.press(
            at(0),
            PressContext {
                last_known: Some(LastKnown {
                    pos: pos(1.0),
                    received_at: at(-5),
                }),
                ..no_ctx()
            },
        );
        let id = w.press(at(2), dev_ctx(1.0, 2));
        w.move_mark(id, pos(2.0), at(3)).unwrap();
        w.on_fix(&dev(3.0), at(4));
        w.silence();
        let s = w.saved();
        assert_eq!(s.version, 1);
        assert!(s.silenced);
        assert_eq!(s.target, Some(id));
        let json = serde_json::to_string(&s).unwrap();
        let back: SavedMob = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        let r = MobWatch::restore(back, at(10));
        assert_eq!(r.saved(), s);
        // Not silenced:
        let mut w = MobWatch::new();
        w.press(at(0), no_ctx());
        assert!(!w.saved().silenced);
    }

    #[test]
    fn restore_with_clock_before_press_does_not_fill_pending() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        // The tablet reboots with its clock hours behind the press.
        let mut r = MobWatch::restore(w.saved(), at(0) - Duration::hours(5));
        r.on_fix(&dev(1.0), at(10) - Duration::hours(5));
        assert_eq!(mark(&r, id).pos, None);
        assert!(active(&r).guidance.is_none());
    }

    #[test]
    fn press_after_state_lost_keeps_raise_order() {
        let mut w = MobWatch::state_lost(at(0));
        w.press(at(1), no_ctx());
        let kinds: Vec<MobCause> = active(&w).causes.into_iter().map(|c| c.cause).collect();
        assert_eq!(kinds, vec![MobCause::StateLost, MobCause::Press]);
    }

    #[test]
    fn press_ignores_non_finite_last_known() {
        for bad in [f64::NAN, f64::INFINITY] {
            let mut w = MobWatch::new();
            let id = w.press(
                at(0),
                PressContext {
                    last_known: Some(LastKnown {
                        pos: LatLon { lat: bad, lon: 1.0 },
                        received_at: at(-5),
                    }),
                    ..no_ctx()
                },
            );
            assert_eq!(mark(&w, id).last_known, None);
            let json = serde_json::to_string(&w.saved()).unwrap();
            let back: SavedMob = serde_json::from_str(&json).unwrap();
            assert_eq!(back.marks.len(), 1);
        }
    }

    #[test]
    fn undo_of_a_placed_pending_mark_is_pending_again() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.move_mark(id, pos(5.0), at(20)).unwrap();
        w.undo_move(id, at(25)).unwrap();
        let m = mark(&w, id);
        assert_eq!(m.pos, None);
        assert_eq!(m.filled_at, None);
        assert_eq!(m.origin, MarkOrigin::Pressed);
        assert_eq!(m.pressed_at, at(0));
        assert!(m.history.is_empty());
        assert!(active(&w).guidance.is_none());
        // A fix may fill it again within 10 minutes of the press.
        w.on_fix(&dev(1.0), at(600));
        assert_eq!(mark(&w, id).pos, Some(pos(1.0)));
    }

    #[test]
    fn an_undone_mark_is_not_filled_after_10_minutes() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        // Placed late: the 10 minutes still count from the press.
        w.move_mark(id, pos(5.0), at(590)).unwrap();
        w.undo_move(id, at(595)).unwrap();
        w.on_fix(&dev(1.0), at(601));
        assert_eq!(mark(&w, id).pos, None);
    }

    #[test]
    fn undo_returns_the_old_position() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), dev_ctx(0.0, 0));
        let before = mark(&w, id);
        w.move_mark(id, pos(5.0), at(10)).unwrap();
        w.move_mark(id, pos(6.0), at(11)).unwrap();
        w.undo_move(id, at(12)).unwrap();
        assert_eq!(mark(&w, id).pos, Some(pos(5.0)));
        assert_eq!(mark(&w, id).history, vec![pos(0.0)]);
        w.undo_move(id, at(13)).unwrap();
        assert_eq!(mark(&w, id), before);
    }

    #[test]
    fn undo_of_a_placed_then_moved_mark_returns_to_the_placed_spot() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.move_mark(id, pos(5.0), at(10)).unwrap();
        w.move_mark(id, pos(6.0), at(11)).unwrap();
        w.undo_move(id, at(12)).unwrap();
        let m = mark(&w, id);
        assert_eq!(m.pos, Some(pos(5.0)));
        assert_eq!(m.origin, MarkOrigin::Placed);
    }

    #[test]
    fn undo_of_nothing_and_of_an_unknown_mark_change_nothing() {
        let mut w = MobWatch::new();
        assert!(matches!(
            w.undo_move(Uuid::new_v4(), at(0)),
            Err(EngineError::NotFound)
        ));
        let filled = w.press(at(0), dev_ctx(0.0, 0));
        let pending = w.press(at(1), no_ctx());
        let before = active(&w).marks;
        for id in [filled, pending] {
            assert!(matches!(
                w.undo_move(id, at(2)),
                Err(EngineError::InvalidInput(_))
            ));
        }
        assert!(matches!(
            w.undo_move(Uuid::new_v4(), at(3)),
            Err(EngineError::NotFound)
        ));
        assert_eq!(active(&w).marks, before);
    }

    #[test]
    fn an_undone_move_is_saved_and_restored() {
        let mut w = MobWatch::new();
        let id = w.press(at(0), no_ctx());
        w.move_mark(id, pos(5.0), at(10)).unwrap();
        w.undo_move(id, at(12)).unwrap();
        let json = serde_json::to_string(&w.saved()).unwrap();
        let mut w = MobWatch::restore(serde_json::from_str(&json).unwrap(), at(60));
        assert_eq!(mark(&w, id).pos, None);
        w.on_fix(&dev(1.0), at(61));
        assert_eq!(mark(&w, id).pos, Some(pos(1.0)));
    }
}
