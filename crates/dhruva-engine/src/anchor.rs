// SPDX-License-Identifier: GPL-3.0-or-later

//! Anchor watch: decides when the crew must be woken.
//!
//! Safety-critical. Prefer a false alarm to a missed one, but never alarm
//! on a single bad fix.
//!
//! # Rules
//! * A fix is *poor* when `accuracy_m > radius_m / 2`, or when its accuracy
//!   or position is not a finite number. Poor fixes never count toward drag
//!   and never reset the drag run. A fix with `accuracy_m: None` counts as
//!   *good*: device GPS always reports accuracy and the simulator reports
//!   5 m, so `None` means "no accuracy information", not "unknown quality".
//! * Drag run: the current run of consecutive good fixes beyond `radius_m`.
//!   A good fix inside the radius ends the run; poor fixes neither count nor
//!   end it. `Dragging` when the run has at least 3 fixes and the latest
//!   fix was received at least 5 s after the run started. It latches until
//!   `disarm` or a new `arm`.
//! * `GpsLost` when no fix of any quality has been received for 30 s.
//!   `PoorAccuracy` when fixes arrive but none is good for 30 s.
//! * Once raised, `GpsLost` or `PoorAccuracy` is *held* until a good fix
//!   inside the radius (or until it turns into `Dragging`). A good fix
//!   outside the radius does not clear it: with sparse fixes a dragging boat
//!   may never collect a drag run between losses, and the alarm must not
//!   silence itself while the boat is outside the circle.
//!
//! # Time
//! One clock only: the *receive time* `now` passed to `arm`, `on_fix` and
//! `on_tick` (system time). Every timer (5 s drag span, 30 s GpsLost, 30 s
//! PoorAccuracy) uses it. `fix.time` (GPS time) is never used, so GPS clock
//! skew, a future-stamped fix or an out-of-order timestamp cannot delay or
//! cause an alarm. If `now` steps backwards (NTP or manual clock change),
//! every stored receive time is shifted back by the same step and the clock
//! is set to `now`: elapsed times are preserved and all timers keep running.
//! A forward step can raise a false `GpsLost` (loud, never silent).
//!
//! # Precedence
//! 1. `Disarmed` (not armed).
//! 2. `NotOnThisDevice`: a saved watch restored on a device whose own GPS
//!    is carried (a phone or tablet), which never runs the anchor watch.
//!    It stays until `disarm`; fixes and time do not change it.
//! 3. `Dragging` (latched): an active alarm is never replaced by another
//!    state, so a later `GpsLost` or good fix back inside the radius does not
//!    change it. Its distance keeps following the latest good fix.
//! 4. `GpsLost`, then `PoorAccuracy` (mutually exclusive by definition), as
//!    the timers find them now.
//! 5. The held `GpsLost` or `PoorAccuracy` (the latest one raised), until a
//!    good fix inside the radius.
//! 6. `Watching`.
//!
//! Only the config is persisted by the engine. After a restart the engine
//! re-arms with it; a drag latch is not persisted, but a boat that is still
//! adrift is detected again within about 5 s of good fixes.

use crate::error::EngineError;
use crate::position::PositionFix;
use crate::signal::{Signal, SignalWatch};
use chrono::{DateTime, Duration, Utc};
use dhruva_core::{LatLon, M_PER_NM, bearing_deg, distance_nm};
use serde::{Deserialize, Serialize};

/// Consecutive good fixes outside the radius needed to declare dragging.
const DRAG_FIXES: u32 = 3;
/// The run of outside fixes must have lasted at least this long.
const DRAG_MIN_SPAN: Duration = Duration::seconds(5);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnchorConfig {
    pub anchor: LatLon,
    pub radius_m: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnchorState {
    Disarmed,
    /// The distance and bearing of the latest good fix since arming; None
    /// until there is one.
    Watching {
        distance_m: Option<f64>,
        bearing_deg: Option<f64>,
    },
    Dragging {
        distance_m: f64,
        /// From the anchor to the boat, as in `Watching`.
        bearing_deg: f64,
    },
    /// The distance and bearing are of the last good fix, if there was one.
    /// Display only.
    GpsLost {
        since: DateTime<Utc>,
        distance_m: Option<f64>,
        bearing_deg: Option<f64>,
    },
    /// The distance and bearing as for `GpsLost`.
    PoorAccuracy {
        accuracy_m: f64,
        distance_m: Option<f64>,
        bearing_deg: Option<f64>,
    },
    /// A saved watch came back on a device that may not run the anchor
    /// watch (its own GPS is carried, not fixed on the boat). An alarm, so
    /// the watch never ends silently.
    NotOnThisDevice,
}

impl AnchorState {
    pub fn is_alarm(&self) -> bool {
        matches!(
            self,
            AnchorState::Dragging { .. }
                | AnchorState::GpsLost { .. }
                | AnchorState::PoorAccuracy { .. }
                | AnchorState::NotOnThisDevice
        )
    }
}

#[derive(Debug, Clone)]
pub struct AnchorWatch {
    cfg: Option<AnchorConfig>,
    state: AnchorState,
    /// The GPS-loss and poor-accuracy timers, started when armed.
    signal: SignalWatch,
    /// Current run of good fixes outside the radius: (receive time of the
    /// first, count).
    run: Option<(DateTime<Utc>, u32)>,
    /// Distance and bearing of the latest good fix.
    last_good_pos: Option<(f64, f64)>,
    latched: bool,
    /// The latest `GpsLost` or `PoorAccuracy` raised, kept until a good fix
    /// inside the radius.
    held: Option<AnchorState>,
    /// Restored on a device that may not run the watch: see
    /// [`AnchorState::NotOnThisDevice`].
    not_here: bool,
}

impl Default for AnchorWatch {
    fn default() -> Self {
        Self::new()
    }
}

impl AnchorWatch {
    pub fn new() -> Self {
        Self {
            cfg: None,
            state: AnchorState::Disarmed,
            signal: SignalWatch::start(DateTime::UNIX_EPOCH),
            run: None,
            last_good_pos: None,
            latched: false,
            held: None,
            not_here: false,
        }
    }

    /// Start watching. Clears any earlier alarm and history. `now` starts
    /// the 30 s timers, so a GPS that never delivers a fix still alarms.
    ///
    /// Rejects a radius that is not finite or not above zero, and an anchor
    /// position that is not finite; the watch is left as it was.
    pub fn arm(&mut self, cfg: AnchorConfig, now: DateTime<Utc>) -> Result<(), EngineError> {
        if !cfg.radius_m.is_finite() || cfg.radius_m <= 0.0 {
            return Err(EngineError::InvalidInput(format!(
                "anchor radius must be a finite number above 0, got {}",
                cfg.radius_m
            )));
        }
        if !cfg.anchor.lat.is_finite() || !cfg.anchor.lon.is_finite() {
            return Err(EngineError::InvalidInput(
                "anchor position is not finite".into(),
            ));
        }
        *self = Self::new();
        self.cfg = Some(cfg);
        self.signal = SignalWatch::start(now);
        self.update_state();
        Ok(())
    }

    /// Bring back a saved watch. On a device that may not run the anchor
    /// watch (`allowed_here` false) it does not watch: it raises
    /// `NotOnThisDevice` until `disarm`.
    pub fn restore(
        &mut self,
        cfg: AnchorConfig,
        now: DateTime<Utc>,
        allowed_here: bool,
    ) -> Result<(), EngineError> {
        self.arm(cfg, now)?;
        if !allowed_here {
            self.not_here = true;
            self.update_state();
        }
        Ok(())
    }

    pub fn disarm(&mut self) {
        *self = Self::new();
    }

    pub fn config(&self) -> Option<AnchorConfig> {
        self.cfg
    }

    pub fn state(&self) -> AnchorState {
        self.state.clone()
    }

    /// Feed a position fix received at `now` (system time). `fix.time` is
    /// not used for any timer.
    pub fn on_fix(&mut self, fix: &PositionFix, now: DateTime<Utc>) -> AnchorState {
        let Some(cfg) = self.cfg else {
            return AnchorState::Disarmed;
        };
        if self.not_here {
            return self.state();
        }
        self.advance(now);
        let rx = now;

        let accuracy_ok = fix.accuracy_m.is_none_or(|a| a <= cfg.radius_m / 2.0);
        let pos_ok = fix.pos.lat.is_finite() && fix.pos.lon.is_finite();
        let good = accuracy_ok && pos_ok;
        self.signal.on_fix(good, fix.accuracy_m, rx);
        if good {
            let dist_m = distance_nm(cfg.anchor, fix.pos) * M_PER_NM;
            self.last_good_pos = Some((dist_m, bearing_deg(cfg.anchor, fix.pos)));
            // The radius is finite (checked in `arm`) and so is `dist_m`.
            if dist_m > cfg.radius_m {
                let (start, count) = self.run.unwrap_or((rx, 0));
                self.run = Some((start, count + 1));
            } else {
                self.run = None;
                self.held = None;
            }
            if self
                .run
                .is_some_and(|(start, n)| n >= DRAG_FIXES && rx - start >= DRAG_MIN_SPAN)
            {
                self.latched = true;
            }
        }
        self.update_state();
        self.state()
    }

    /// Advance the clock; call about once a second. Raises `GpsLost` and
    /// `PoorAccuracy` when fixes stop or stay poor.
    pub fn on_tick(&mut self, now: DateTime<Utc>) -> AnchorState {
        if self.cfg.is_none() {
            return AnchorState::Disarmed;
        }
        self.advance(now);
        self.update_state();
        self.state()
    }

    /// Move the clock to `now`. On a backward step the signal timers shift
    /// their own times; shift the drag run and the held alarm by the same
    /// step so elapsed durations are unchanged.
    fn advance(&mut self, now: DateTime<Utc>) {
        if let Some(step) = self.signal.advance(now) {
            self.run = self.run.map(|(t, n)| (t - step, n));
            if let Some(AnchorState::GpsLost { since, .. }) = &mut self.held {
                *since -= step;
            }
        }
    }

    /// Re-evaluate, and hold a signal alarm that has just been raised.
    fn update_state(&mut self) {
        self.state = self.evaluate();
        if matches!(
            self.state,
            AnchorState::GpsLost { .. } | AnchorState::PoorAccuracy { .. }
        ) {
            self.held = Some(self.state.clone());
        }
    }

    /// Pure function of the stored history (with the held alarm) and the signal timers; see the precedence
    /// list in the module docs.
    fn evaluate(&self) -> AnchorState {
        if self.cfg.is_none() {
            return AnchorState::Disarmed;
        }
        if self.not_here {
            return AnchorState::NotOnThisDevice;
        }
        if self.latched {
            // Latched by good fixes, so there is a last one.
            let (distance_m, bearing_deg) = self.last_good_pos.unwrap_or((0.0, 0.0));
            return AnchorState::Dragging {
                distance_m,
                bearing_deg,
            };
        }
        let last_m = self.last_good_pos.map(|(d, _)| d);
        let last_deg = self.last_good_pos.map(|(_, b)| b);
        match self.signal.evaluate() {
            Signal::GpsLost { since } => {
                return AnchorState::GpsLost {
                    since,
                    distance_m: last_m,
                    bearing_deg: last_deg,
                };
            }
            Signal::PoorAccuracy { accuracy_m } => {
                return AnchorState::PoorAccuracy {
                    accuracy_m,
                    distance_m: last_m,
                    bearing_deg: last_deg,
                };
            }
            Signal::Ok => {}
        }
        if let Some(held) = &self.held {
            // The same alarm, with the newest good fix's distance.
            let mut held = held.clone();
            if let AnchorState::GpsLost {
                distance_m,
                bearing_deg,
                ..
            }
            | AnchorState::PoorAccuracy {
                distance_m,
                bearing_deg,
                ..
            } = &mut held
            {
                (*distance_m, *bearing_deg) = (last_m, last_deg);
            }
            return held;
        }
        AnchorState::Watching {
            distance_m: last_m,
            bearing_deg: last_deg,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::FixSource;
    use chrono::TimeZone;
    use dhruva_core::destination;

    const R: f64 = 50.0;

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 19, 22, 0, 0).unwrap()
    }
    fn at(s: i64) -> DateTime<Utc> {
        t0() + Duration::seconds(s)
    }
    fn anchor() -> LatLon {
        LatLon {
            lat: 15.0,
            lon: 73.8,
        }
    }
    #[test]
    fn restored_where_not_allowed_alarms_until_disarmed() {
        let cfg = AnchorConfig {
            anchor: anchor(),
            radius_m: R,
        };
        let mut w = AnchorWatch::new();
        w.restore(cfg, t0(), false).unwrap();
        assert_eq!(w.state(), AnchorState::NotOnThisDevice);
        assert!(w.state().is_alarm());
        assert_eq!(w.config(), Some(cfg));
        for s in 1..60 {
            assert_eq!(
                w.on_fix(&fix(s, 0.0, Some(3.0)), at(s)),
                AnchorState::NotOnThisDevice
            );
            assert_eq!(w.on_tick(at(s)), AnchorState::NotOnThisDevice);
        }
        w.disarm();
        assert_eq!(w.state(), AnchorState::Disarmed);
        // Allowed: a plain restore.
        w.restore(cfg, t0(), true).unwrap();
        assert!(matches!(w.state(), AnchorState::Watching { .. }));
        // A bad config is still refused.
        let mut w = AnchorWatch::new();
        let bad = AnchorConfig {
            radius_m: -1.0,
            ..cfg
        };
        assert!(w.restore(bad, t0(), false).is_err());
        assert_eq!(w.state(), AnchorState::Disarmed);
    }

    fn armed() -> AnchorWatch {
        let mut w = AnchorWatch::new();
        w.arm(
            AnchorConfig {
                anchor: anchor(),
                radius_m: R,
            },
            t0(),
        )
        .unwrap();
        w
    }
    /// Fix `dist_m` metres from the anchor (bearing 90) at t0 + `s` seconds.
    fn fix(s: i64, dist_m: f64, acc: Option<f64>) -> PositionFix {
        PositionFix {
            pos: destination(anchor(), 90.0, dist_m / M_PER_NM),
            sog_kn: None,
            cog_deg: None,
            accuracy_m: acc,
            time: at(s),
            source: FixSource::Device,
        }
    }
    fn good(s: i64, dist_m: f64) -> PositionFix {
        fix(s, dist_m, Some(5.0))
    }
    fn assert_lost(st: AnchorState, at: DateTime<Utc>) {
        assert!(
            matches!(st, AnchorState::GpsLost { since, .. } if since == at),
            "{st:?}"
        );
    }
    fn assert_poor(st: AnchorState, worst_m: f64) {
        assert!(
            matches!(st, AnchorState::PoorAccuracy { accuracy_m, .. } if accuracy_m == worst_m),
            "{st:?}"
        );
    }

    #[test]
    fn disarmed_by_default_and_ignores_input() {
        let mut w = AnchorWatch::new();
        assert_eq!(w.state(), AnchorState::Disarmed);
        assert_eq!(w.config(), None);
        assert_eq!(w.on_fix(&good(0, 500.0), at(0)), AnchorState::Disarmed);
        assert_eq!(w.on_tick(at(100)), AnchorState::Disarmed);
        assert!(!w.state().is_alarm());
    }

    #[test]
    fn inside_radius_is_watching() {
        let mut w = armed();
        match w.on_fix(&good(1, 20.0), at(1)) {
            AnchorState::Watching {
                distance_m,
                bearing_deg,
            } => {
                let (distance_m, bearing_deg) = (distance_m.unwrap(), bearing_deg.unwrap());
                assert!((distance_m - 20.0).abs() < 0.5, "{distance_m}");
                assert!((bearing_deg - 90.0).abs() < 1.0, "{bearing_deg}");
            }
            s => panic!("{s:?}"),
        }
        assert_eq!(w.state(), w.on_tick(at(2)));
        assert!(!w.state().is_alarm());
    }

    fn watching(st: AnchorState) -> Option<f64> {
        match st {
            AnchorState::Watching {
                distance_m,
                bearing_deg,
            } => {
                assert_eq!(distance_m.is_some(), bearing_deg.is_some());
                distance_m
            }
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn watching_has_no_distance_until_a_good_fix() {
        let mut w = armed();
        assert_eq!(watching(w.state()), None);
        assert_eq!(watching(w.on_tick(at(1))), None);
        // A poor fix says nothing of where the boat is.
        assert_eq!(watching(w.on_fix(&fix(2, 10.0, Some(80.0)), at(2))), None);
        // A good fix right at the anchor: 0 m, and known.
        let mut at_anchor = good(3, 0.0);
        at_anchor.pos = anchor();
        assert_eq!(watching(w.on_fix(&at_anchor, at(3))), Some(0.0));
        assert_eq!(watching(w.on_tick(at(4))), Some(0.0));
        // Arming again starts over.
        w.arm(w.config().unwrap(), at(5)).unwrap();
        assert_eq!(watching(w.state()), None);
    }

    #[test]
    fn config_roundtrips_and_serializes() {
        let w = armed();
        let cfg = w.config().unwrap();
        let json = serde_json::to_string(&cfg).unwrap();
        let back: AnchorConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn three_fixes_outside_over_5s_is_dragging() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0), at(0));
        w.on_fix(&good(3, 70.0), at(3));
        match w.on_fix(&good(6, 80.0), at(6)) {
            AnchorState::Dragging { distance_m, .. } => {
                assert!((distance_m - 80.0).abs() < 0.5)
            }
            s => panic!("{s:?}"),
        }
        assert!(w.state().is_alarm());
    }

    #[test]
    fn exactly_5s_span_is_dragging_and_exactly_radius_is_inside() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0), at(0));
        w.on_fix(&good(2, 60.0), at(2));
        assert!(w.on_fix(&good(5, 60.0), at(5)).is_alarm());

        // Exactly at the radius is not beyond it.
        let mut w = armed();
        w.on_fix(&good(0, 49.9), at(0));
        w.on_fix(&good(3, 49.9), at(3));
        assert!(!w.on_fix(&good(6, 49.9), at(6)).is_alarm());
    }

    #[test]
    fn dragging_latches_until_disarm() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0), at(0));
        w.on_fix(&good(3, 60.0), at(3));
        assert!(w.on_fix(&good(6, 60.0), at(6)).is_alarm());
        // Back inside the radius: still dragging.
        for s in 7..20 {
            assert!(
                matches!(w.on_fix(&good(s, 5.0), at(s)), AnchorState::Dragging { .. }),
                "t={s}"
            );
        }
        assert!(matches!(w.on_tick(at(21)), AnchorState::Dragging { .. }));
        w.disarm();
        assert_eq!(w.state(), AnchorState::Disarmed);
        assert_eq!(w.config(), None);
        // Re-arm clears the latch.
        let cfg = AnchorConfig {
            anchor: anchor(),
            radius_m: R,
        };
        let mut w2 = armed();
        w2.on_fix(&good(0, 60.0), at(0));
        w2.on_fix(&good(3, 60.0), at(3));
        w2.on_fix(&good(6, 60.0), at(6));
        w2.arm(cfg, at(7)).unwrap();
        assert!(!w2.state().is_alarm());
        assert!(!w2.on_fix(&good(8, 5.0), at(8)).is_alarm());
    }

    #[test]
    fn poor_accuracy_fixes_ignored() {
        let mut w = armed();
        // 200 m away but accuracy 80 m (> 25 m = radius/2): not Dragging.
        for s in [0, 3, 6, 9, 12] {
            let st = w.on_fix(&fix(s, 200.0, Some(80.0)), at(s));
            assert!(!matches!(st, AnchorState::Dragging { .. }), "t={s} {st:?}");
        }
    }

    #[test]
    fn poor_fixes_do_not_reset_the_drag_counter() {
        let mut w = armed();
        w.on_fix(&good(0, 200.0), at(0));
        w.on_fix(&fix(2, 5.0, Some(80.0)), at(2)); // poor "inside" fix: ignored
        w.on_fix(&good(4, 200.0), at(4));
        w.on_fix(&fix(5, 5.0, Some(80.0)), at(5));
        assert!(w.on_fix(&good(6, 200.0), at(6)).is_alarm());
    }

    #[test]
    fn accuracy_threshold_is_half_the_radius() {
        let mut w = armed();
        // accuracy exactly radius/2 is still good.
        w.on_fix(&fix(0, 200.0, Some(25.0)), at(0));
        w.on_fix(&fix(3, 200.0, Some(25.0)), at(3));
        assert!(w.on_fix(&fix(6, 200.0, Some(25.0)), at(6)).is_alarm());
    }

    #[test]
    fn missing_accuracy_counts_as_good() {
        let mut w = armed();
        w.on_fix(&fix(0, 200.0, None), at(0));
        w.on_fix(&fix(3, 200.0, None), at(3));
        assert!(w.on_fix(&fix(6, 200.0, None), at(6)).is_alarm());
    }

    #[test]
    fn nan_accuracy_or_position_is_poor_not_good() {
        let mut w = armed();
        for s in [0, 3, 6] {
            let st = w.on_fix(&fix(s, 200.0, Some(f64::NAN)), at(s));
            assert!(!matches!(st, AnchorState::Dragging { .. }));
        }
        let mut w = armed();
        for s in [0, 3, 6] {
            let mut f = good(s, 10.0);
            f.pos.lat = f64::NAN;
            assert!(!matches!(w.on_fix(&f, at(s)), AnchorState::Dragging { .. }));
        }
        // ... and they do not refresh the good-fix timer.
        assert!(matches!(
            w.on_tick(at(31)),
            AnchorState::PoorAccuracy { .. }
        ));
    }

    #[test]
    fn poor_accuracy_for_30s_alarms() {
        let mut w = armed();
        let mut s = 0;
        while s < 29 {
            let st = w.on_fix(&fix(s, 10.0, Some(80.0)), at(s));
            assert!(!st.is_alarm(), "t={s} {st:?}");
            s += 5;
        }
        match w.on_fix(&fix(30, 10.0, Some(80.0)), at(30)) {
            AnchorState::PoorAccuracy { accuracy_m, .. } => assert_eq!(accuracy_m, 80.0),
            st => panic!("{st:?}"),
        }
        // Recovers on a good fix.
        assert!(matches!(
            w.on_fix(&good(31, 10.0), at(31)),
            AnchorState::Watching { .. }
        ));
    }

    #[test]
    fn gps_lost_after_30s_without_fix() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        assert!(!w.on_tick(at(29)).is_alarm());
        assert_lost(w.on_tick(at(30)), at(0));
        assert!(w.state().is_alarm());
        assert_lost(w.on_tick(at(300)), at(0));
    }

    #[test]
    fn gps_lost_when_no_fix_ever_arrives() {
        let mut w = armed();
        assert!(!w.on_tick(at(29)).is_alarm());
        assert_lost(w.on_tick(at(30)), at(0));
    }

    #[test]
    fn gps_recovers_on_good_fix() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        assert!(w.on_tick(at(40)).is_alarm());
        assert!(matches!(
            w.on_fix(&good(41, 12.0), at(41)),
            AnchorState::Watching { .. }
        ));
        assert!(!w.on_tick(at(42)).is_alarm());
    }

    #[test]
    fn poor_fix_after_gps_lost_keeps_alarming() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        assert!(w.on_tick(at(40)).is_alarm());
        // Poor fix: GPS is back but unusable; must not fall silent.
        assert!(w.on_fix(&fix(41, 10.0, Some(80.0)), at(41)).is_alarm());
        assert!(w.on_tick(at(42)).is_alarm());
    }

    #[test]
    fn dragging_wins_over_gps_lost_and_poor_accuracy() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0), at(0));
        w.on_fix(&good(3, 60.0), at(3));
        assert!(matches!(
            w.on_fix(&good(6, 60.0), at(6)),
            AnchorState::Dragging { .. }
        ));
        // GPS then goes away: still Dragging, not GpsLost.
        assert!(matches!(w.on_tick(at(60)), AnchorState::Dragging { .. }));
        // Then only poor fixes: still Dragging.
        assert!(matches!(
            w.on_fix(&fix(61, 5.0, Some(80.0)), at(61)),
            AnchorState::Dragging { .. }
        ));
        assert!(matches!(w.on_tick(at(200)), AnchorState::Dragging { .. }));
    }

    #[test]
    fn armed_state_survives_restart() {
        let w = armed();
        let json = serde_json::to_string(&w.config().unwrap()).unwrap();
        // "Restart": a fresh watch re-armed from the persisted config.
        let cfg: AnchorConfig = serde_json::from_str(&json).unwrap();
        let mut w2 = AnchorWatch::new();
        w2.arm(cfg, at(3600)).unwrap();
        assert_eq!(w2.config(), w.config());
        assert!(matches!(w2.state(), AnchorState::Watching { .. }));
        assert!(matches!(
            w2.on_fix(&good(3601, 10.0), at(3601)),
            AnchorState::Watching { .. }
        ));
    }

    #[test]
    fn state_serializes() {
        for s in [
            AnchorState::Disarmed,
            AnchorState::Watching {
                distance_m: Some(1.0),
                bearing_deg: Some(2.0),
            },
            AnchorState::Watching {
                distance_m: None,
                bearing_deg: None,
            },
            AnchorState::Dragging {
                distance_m: 3.0,
                bearing_deg: 5.0,
            },
            AnchorState::GpsLost {
                since: t0(),
                distance_m: Some(3.0),
                bearing_deg: None,
            },
            AnchorState::PoorAccuracy {
                accuracy_m: 4.0,
                distance_m: None,
                bearing_deg: Some(5.0),
            },
        ] {
            let j = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<AnchorState>(&j).unwrap(), s);
        }
    }

    /// The distance and bearing a state carries, if any.
    fn shown(s: &AnchorState) -> (Option<f64>, Option<f64>) {
        match *s {
            AnchorState::Dragging {
                distance_m,
                bearing_deg,
            } => (Some(distance_m), Some(bearing_deg)),
            AnchorState::GpsLost {
                distance_m,
                bearing_deg,
                ..
            }
            | AnchorState::PoorAccuracy {
                distance_m,
                bearing_deg,
                ..
            } => (distance_m, bearing_deg),
            _ => panic!("{s:?}"),
        }
    }

    fn assert_at(s: &AnchorState, dist_m: f64, bearing: f64) {
        let (d, b) = shown(s);
        assert!((d.expect("distance") - dist_m).abs() < 0.5, "{s:?}");
        assert!((b.expect("bearing") - bearing).abs() < 1.0, "{s:?}");
    }

    #[test]
    fn dragging_carries_the_bearing_from_anchor_to_boat() {
        let mut w = armed();
        for s in [0, 3, 6] {
            w.on_fix(&good(s, 80.0), at(s));
        }
        assert_at(&w.state(), 80.0, 90.0);
        // It follows the boat.
        let mut f = good(7, 0.0);
        f.pos = destination(anchor(), 200.0, 120.0 / M_PER_NM);
        let st = w.on_fix(&f, at(7));
        assert!(matches!(st, AnchorState::Dragging { .. }));
        assert_at(&st, 120.0, 200.0);
    }

    #[test]
    fn gps_lost_and_poor_accuracy_carry_the_last_good_distance() {
        let mut w = armed();
        w.on_fix(&good(1, 20.0), at(1));
        let st = w.on_tick(at(31));
        assert!(matches!(st, AnchorState::GpsLost { .. }), "{st:?}");
        assert_at(&st, 20.0, 90.0);

        let mut w = armed();
        w.on_fix(&good(1, 20.0), at(1));
        for s in [10, 20, 31] {
            w.on_fix(&fix(s, 300.0, Some(80.0)), at(s));
        }
        let st = w.state();
        assert!(matches!(st, AnchorState::PoorAccuracy { .. }), "{st:?}");
        // The poor fixes are not the distance shown.
        assert_at(&st, 20.0, 90.0);
    }

    #[test]
    fn no_distance_when_there_never_was_a_good_fix() {
        let mut w = armed();
        let st = w.on_tick(at(30));
        assert!(matches!(st, AnchorState::GpsLost { .. }), "{st:?}");
        assert_eq!(shown(&st), (None, None));

        let mut w = armed();
        for s in [10, 20, 30] {
            w.on_fix(&fix(s, 20.0, Some(80.0)), at(s));
        }
        let st = w.on_tick(at(30));
        assert!(matches!(st, AnchorState::PoorAccuracy { .. }), "{st:?}");
        assert_eq!(shown(&st), (None, None));
    }

    #[test]
    fn a_held_alarm_shows_the_newest_good_distance() {
        let mut w = armed();
        w.on_tick(at(30));
        // Outside the circle: the alarm is held, with the new distance.
        let st = w.on_fix(&good(40, 70.0), at(40));
        assert!(matches!(st, AnchorState::GpsLost { .. }), "{st:?}");
        assert_at(&st, 70.0, 90.0);
    }

    #[test]
    fn single_outlier_does_not_alarm() {
        let mut w = armed();
        for (s, d) in [
            (0, 10.0),
            (2, 200.0),
            (4, 10.0),
            (6, 200.0),
            (8, 10.0),
            (10, 200.0),
        ] {
            assert!(!w.on_fix(&good(s, d), at(s)).is_alarm(), "t={s}");
        }
    }

    #[test]
    fn two_outside_fixes_far_apart_are_not_dragging() {
        let mut w = armed();
        w.on_fix(&good(0, 200.0), at(0));
        assert!(!w.on_fix(&good(10, 200.0), at(10)).is_alarm());
    }

    #[test]
    fn three_fixes_outside_within_2s_is_not_yet_dragging() {
        let mut w = armed();
        w.on_fix(&good(0, 200.0), at(0));
        w.on_fix(&good(1, 200.0), at(1));
        assert!(matches!(
            w.on_fix(&good(2, 200.0), at(2)),
            AnchorState::Watching { .. }
        ));
        assert!(!w.on_fix(&good(4, 200.0), at(4)).is_alarm());
        assert!(w.on_fix(&good(5, 200.0), at(5)).is_alarm());
    }

    #[test]
    fn drag_at_1hz() {
        let mut w = armed();
        let mut first = None;
        for s in 0..120 {
            if w.on_fix(&good(s, 300.0), at(s)).is_alarm() && first.is_none() {
                first = Some(s);
            }
        }
        assert_eq!(first, Some(5));
    }

    #[test]
    fn drag_at_10hz() {
        let mut w = armed();
        let mut first = None;
        for k in 0..100 {
            let now = t0() + Duration::milliseconds(k * 100);
            let mut f = good(0, 300.0);
            f.time = now;
            if w.on_fix(&f, now).is_alarm() && first.is_none() {
                first = Some(k);
            }
        }
        assert_eq!(first, Some(50));
    }

    #[test]
    fn inside_fix_resets_drag_run() {
        let mut w = armed();
        w.on_fix(&good(0, 200.0), at(0));
        w.on_fix(&good(2, 200.0), at(2));
        w.on_fix(&good(4, 200.0), at(4));
        // Back inside just before the 5 s span: run restarts.
        assert!(!w.on_fix(&good(4, 10.0), at(4)).is_alarm());
        w.on_fix(&good(5, 200.0), at(5));
        w.on_fix(&good(8, 200.0), at(8));
        assert!(!w.on_fix(&good(9, 200.0), at(9)).is_alarm());
        assert!(w.on_fix(&good(10, 200.0), at(10)).is_alarm());
    }

    #[test]
    fn future_stamped_fix_does_not_silence() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        w.on_fix(&good(3600, 10.0), at(1)); // GPS time wildly ahead
        let mut s = 2;
        while s <= 58 {
            w.on_fix(&good(s, 300.0), at(s));
            w.on_tick(at(s));
            s += 2;
        }
        assert!(matches!(w.on_tick(at(120)), AnchorState::Dragging { .. }));
    }

    #[test]
    fn future_stamped_fix_does_not_hide_gps_lost() {
        let mut w = armed();
        w.on_fix(&good(3600, 10.0), at(1));
        assert!(matches!(w.on_tick(at(40)), AnchorState::GpsLost { .. }));
    }

    #[test]
    fn gps_time_skew_does_not_cause_gps_lost() {
        let mut w = armed();
        let mut s = 0;
        while s <= 300 {
            let mut f = good(0, 10.0);
            f.time = at(s - 60); // GPS clock 60 s behind
            assert!(!w.on_fix(&f, at(s)).is_alarm(), "t={s}");
            assert!(!w.on_tick(at(s)).is_alarm(), "t={s}");
            s += 5;
        }
    }

    #[test]
    fn clock_step_back_keeps_elapsed_time() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        assert!(w.on_tick(at(40)).is_alarm());
        // A backward step must not clear GpsLost (elapsed time is kept).
        assert!(w.on_tick(at(10)).is_alarm());
        assert!(matches!(
            w.on_fix(&good(2, 10.0), at(2)),
            AnchorState::Watching { .. }
        ));
    }

    #[test]
    fn arm_rejects_bad_radius() {
        for r in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -5.0] {
            let mut w = AnchorWatch::new();
            let cfg = AnchorConfig {
                anchor: anchor(),
                radius_m: r,
            };
            assert!(
                matches!(w.arm(cfg, t0()), Err(EngineError::InvalidInput(_))),
                "r={r}"
            );
            assert_eq!(w.state(), AnchorState::Disarmed);
        }
        let mut w = AnchorWatch::new();
        let bad = AnchorConfig {
            anchor: LatLon {
                lat: f64::NAN,
                lon: 1.0,
            },
            radius_m: R,
        };
        assert!(w.arm(bad, t0()).is_err());
    }

    #[test]
    fn backward_clock_step_during_drag_run_still_alarms() {
        let mut w = armed();
        let hour = Duration::hours(1);
        w.on_fix(&good(0, 200.0), at(0));
        w.on_fix(&good(1, 200.0), at(1));
        w.on_fix(&good(2, 200.0), at(2));
        // System clock steps back one hour; fixes keep coming at 1 Hz.
        let mut first = None;
        for k in 3..20 {
            let now = at(k) - hour;
            if w.on_fix(&good(k, 200.0), now).is_alarm() && first.is_none() {
                first = Some(k);
            }
        }
        // The step swallows the 1 s between fixes 2 and 3, so the run
        // reaches 5 s one fix later than without a step.
        assert_eq!(first, Some(6));
    }

    #[test]
    fn backward_clock_step_during_gps_loss_still_alarms() {
        let mut w = armed();
        let hour = Duration::hours(1);
        w.on_fix(&good(0, 10.0), at(0));
        assert!(!w.on_tick(at(10) - hour).is_alarm());
        // The step itself counts as 0 s; 30 s of tick time must follow.
        assert!(!w.on_tick(at(39) - hour).is_alarm());
        assert!(matches!(
            w.on_tick(at(40) - hour),
            AnchorState::GpsLost { .. }
        ));
    }

    #[test]
    fn rearm_mid_run_clears_run() {
        let mut w = armed();
        w.on_fix(&good(0, 200.0), at(0));
        w.on_fix(&good(2, 200.0), at(2));
        w.arm(
            AnchorConfig {
                anchor: anchor(),
                radius_m: R,
            },
            at(3),
        )
        .unwrap();
        // Old run is gone: needs a fresh 3 fixes spanning 5 s.
        w.on_fix(&good(4, 200.0), at(4));
        w.on_fix(&good(6, 200.0), at(6));
        assert!(!w.on_fix(&good(8, 200.0), at(8)).is_alarm());
        assert!(w.on_fix(&good(9, 200.0), at(9)).is_alarm());
    }

    #[test]
    fn good_fix_outside_radius_after_gps_lost_keeps_alarming() {
        // A dragging boat with sparse fixes, 45 s apart, all outside.
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        assert!(matches!(w.on_tick(at(30)), AnchorState::GpsLost { .. }));
        let mut t = 45;
        for k in 0..3 {
            let st = w.on_fix(&good(t, 120.0 + f64::from(k) * 30.0), at(t));
            assert!(st.is_alarm(), "fix at t={t}: {st:?}");
            for s in t + 1..t + 45 {
                assert!(w.on_tick(at(s)).is_alarm(), "tick at t={s}");
            }
            t += 45;
        }
        // The third outside fix completes a drag run.
        assert!(
            matches!(w.state(), AnchorState::Dragging { .. }),
            "{:?}",
            w.state()
        );
    }

    #[test]
    fn good_fix_outside_radius_after_poor_accuracy_keeps_alarming() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        for s in (5..=30).step_by(5) {
            w.on_fix(&fix(s, 10.0, Some(80.0)), at(s));
        }
        assert!(matches!(w.state(), AnchorState::PoorAccuracy { .. }));
        let st = w.on_fix(&good(31, 200.0), at(31));
        assert_poor(st, 80.0);
        assert!(w.on_tick(at(32)).is_alarm());
        // A good fix inside the radius ends the alarm.
        assert!(matches!(
            w.on_fix(&good(33, 10.0), at(33)),
            AnchorState::Watching { .. }
        ));
    }

    #[test]
    fn held_alarm_gives_way_to_a_fresher_one() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0), at(0));
        for s in (5..=30).step_by(5) {
            w.on_fix(&fix(s, 10.0, Some(80.0)), at(s));
        }
        w.on_fix(&good(31, 200.0), at(31));
        // Then the GPS goes silent: GpsLost replaces the held PoorAccuracy.
        assert_lost(w.on_tick(at(61)), at(31));
    }

    #[test]
    fn backward_clock_step_keeps_poor_accuracy_timer() {
        let mut w = armed();
        let hour = Duration::hours(1);
        w.on_fix(&good(0, 10.0), at(0));
        // Clock steps back an hour; from then on only poor fixes arrive. The
        // step swallows 1 s, so the good fix is 30 s old at t=31.
        for s in [1, 10, 20, 30] {
            let st = w.on_fix(&fix(s, 10.0, Some(80.0)), at(s) - hour);
            assert!(!st.is_alarm(), "t={s} {st:?}");
        }
        assert_poor(w.on_fix(&fix(31, 10.0, Some(80.0)), at(31) - hour), 80.0);
    }
}
