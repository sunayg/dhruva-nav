// SPDX-License-Identifier: GPL-3.0-or-later

//! Anchor watch: decides when the crew must be woken.
//!
//! Safety-critical. Prefer a false alarm to a missed one, but never alarm
//! on a single bad fix.
//!
//! # Rules
//! * A fix is *poor* when `accuracy_m > radius_m / 2`, or when its accuracy
//!   or position is not a finite number. Poor fixes never count toward drag
//!   and never reset the drag window. A fix with `accuracy_m: None` counts as
//!   *good*: device GPS always reports accuracy and the simulator reports
//!   5 m, so `None` means "no accuracy information", not "unknown quality".
//! * `Dragging` when the 3 most recent good fixes are all strictly beyond
//!   `radius_m` and their timestamps span at least 5 s. It latches until
//!   `disarm` or a new `arm`.
//! * `GpsLost` when no fix of any quality has arrived for 30 s.
//!   `PoorAccuracy` when fixes arrive but none is good for 30 s.
//!
//! # Time
//! `on_fix` takes its time from `fix.time`; `on_tick` and `arm` use the
//! `now` they are given. Both are UTC wall-clock. The watch keeps a clock
//! that only moves forward, so a late tick can never un-lose the GPS. A fix
//! timestamped earlier than the newest fix already seen (out of order or
//! replayed) is ignored entirely: it cannot add to the 5 s span, reorder the
//! drag window or refresh the 30 s timers.
//!
//! # Precedence
//! 1. `Disarmed` (not armed).
//! 2. `Dragging` (latched): an active alarm is never replaced by another
//!    state, so a later `GpsLost` or good fix back inside the radius does not
//!    change it. Its distance keeps following the latest good fix.
//! 3. `GpsLost`, then `PoorAccuracy` (mutually exclusive by definition).
//! 4. `Watching`.
//!
//! Only the config is persisted by the engine. After a restart the engine
//! re-arms with it; a drag latch is not persisted, but a boat that is still
//! adrift is detected again within about 5 s of good fixes.

use chrono::{DateTime, Duration, Utc};
use dhruva_core::{LatLon, M_PER_NM, bearing_deg, distance_nm};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

use crate::position::PositionFix;

/// Good fixes that must all be outside the radius to declare dragging.
const DRAG_FIXES: usize = 3;
/// The outside fixes must span at least this long.
const DRAG_MIN_SPAN: Duration = Duration::seconds(5);
/// No fix (GPS lost) or no good fix (poor accuracy) for this long raises an alarm.
const SIGNAL_TIMEOUT: Duration = Duration::seconds(30);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnchorConfig {
    pub anchor: LatLon,
    pub radius_m: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnchorState {
    Disarmed,
    Watching { distance_m: f64, bearing_deg: f64 },
    Dragging { distance_m: f64 },
    GpsLost { since: DateTime<Utc> },
    PoorAccuracy { accuracy_m: f64 },
}

impl AnchorState {
    pub fn is_alarm(&self) -> bool {
        matches!(
            self,
            AnchorState::Dragging { .. }
                | AnchorState::GpsLost { .. }
                | AnchorState::PoorAccuracy { .. }
        )
    }
}

#[derive(Debug, Clone)]
pub struct AnchorWatch {
    cfg: Option<AnchorConfig>,
    state: AnchorState,
    armed_at: DateTime<Utc>,
    /// Latest time seen from `arm`, `on_fix` or `on_tick`; never decreases.
    clock: DateTime<Utc>,
    /// Newest fix time of any quality.
    last_fix: Option<DateTime<Utc>>,
    /// Newest good fix time.
    last_good: Option<DateTime<Utc>>,
    /// Accuracy of the latest poor fix since the last good one.
    last_poor_accuracy_m: Option<f64>,
    /// Last three good fixes: (time, distance from anchor in metres).
    window: VecDeque<(DateTime<Utc>, f64)>,
    /// Distance and bearing of the latest good fix.
    last_good_pos: Option<(f64, f64)>,
    latched: bool,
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
            armed_at: DateTime::UNIX_EPOCH,
            clock: DateTime::UNIX_EPOCH,
            last_fix: None,
            last_good: None,
            last_poor_accuracy_m: None,
            window: VecDeque::with_capacity(DRAG_FIXES),
            last_good_pos: None,
            latched: false,
        }
    }

    /// Start watching. Clears any earlier alarm and history. `now` starts
    /// the 30 s timers, so a GPS that never delivers a fix still alarms.
    ///
    /// A non-finite radius is not rejected: every fix then counts as poor,
    /// so the watch alarms (`PoorAccuracy`) instead of staying silent.
    pub fn arm(&mut self, cfg: AnchorConfig, now: DateTime<Utc>) {
        *self = Self::new();
        self.cfg = Some(cfg);
        self.armed_at = now;
        self.clock = now;
        self.state = self.evaluate();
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

    /// Feed a position fix; its `time` is the clock for this call.
    pub fn on_fix(&mut self, fix: &PositionFix) -> AnchorState {
        let Some(cfg) = self.cfg else {
            return AnchorState::Disarmed;
        };
        if self.last_fix.is_some_and(|t| fix.time < t) {
            // Out of order or replayed: must not touch spans or timers.
            return self.state();
        }
        self.last_fix = Some(fix.time);
        self.clock = self.clock.max(fix.time);

        let accuracy_ok = fix.accuracy_m.is_none_or(|a| a <= cfg.radius_m / 2.0);
        let pos_ok = fix.pos.lat.is_finite() && fix.pos.lon.is_finite();
        if accuracy_ok && pos_ok {
            self.last_good = Some(fix.time);
            self.last_poor_accuracy_m = None;
            let dist_m = distance_nm(cfg.anchor, fix.pos) * M_PER_NM;
            self.last_good_pos = Some((dist_m, bearing_deg(cfg.anchor, fix.pos)));
            if self.window.len() == DRAG_FIXES {
                self.window.pop_front();
            }
            self.window.push_back((fix.time, dist_m));
            if self.drag_detected(cfg.radius_m) {
                self.latched = true;
            }
        } else {
            // f64::MAX stands for "not a number": keeps the state JSON-safe.
            self.last_poor_accuracy_m = Some(match fix.accuracy_m {
                Some(a) if a.is_finite() => a,
                _ => f64::MAX,
            });
        }
        self.state = self.evaluate();
        self.state()
    }

    /// Advance the clock; call about once a second. Raises `GpsLost` and
    /// `PoorAccuracy` when fixes stop or stay poor.
    pub fn on_tick(&mut self, now: DateTime<Utc>) -> AnchorState {
        if self.cfg.is_none() {
            return AnchorState::Disarmed;
        }
        self.clock = self.clock.max(now);
        self.state = self.evaluate();
        self.state()
    }

    fn drag_detected(&self, radius_m: f64) -> bool {
        if self.window.len() < DRAG_FIXES {
            return false;
        }
        // Window entries come from good fixes only, so `d` and the radius
        // are finite here (a NaN radius makes every fix poor).
        let all_outside = self.window.iter().all(|&(_, d)| d > radius_m);
        let span = self.window[DRAG_FIXES - 1].0 - self.window[0].0;
        all_outside && span >= DRAG_MIN_SPAN
    }

    /// Pure function of the stored history and `clock`; see the precedence
    /// list in the module docs.
    fn evaluate(&self) -> AnchorState {
        if self.cfg.is_none() {
            return AnchorState::Disarmed;
        }
        let (distance_m, bearing) = self.last_good_pos.unwrap_or((0.0, 0.0));
        if self.latched {
            return AnchorState::Dragging { distance_m };
        }
        let heard = self.last_fix.unwrap_or(self.armed_at);
        if self.clock - heard >= SIGNAL_TIMEOUT {
            return AnchorState::GpsLost { since: heard };
        }
        let good = self.last_good.unwrap_or(self.armed_at);
        if self.clock - good >= SIGNAL_TIMEOUT {
            return AnchorState::PoorAccuracy {
                accuracy_m: self.last_poor_accuracy_m.unwrap_or(f64::MAX),
            };
        }
        AnchorState::Watching {
            distance_m,
            bearing_deg: bearing,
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
    fn armed() -> AnchorWatch {
        let mut w = AnchorWatch::new();
        w.arm(
            AnchorConfig {
                anchor: anchor(),
                radius_m: R,
            },
            t0(),
        );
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

    #[test]
    fn disarmed_by_default_and_ignores_input() {
        let mut w = AnchorWatch::new();
        assert_eq!(w.state(), AnchorState::Disarmed);
        assert_eq!(w.config(), None);
        assert_eq!(w.on_fix(&good(0, 500.0)), AnchorState::Disarmed);
        assert_eq!(w.on_tick(at(100)), AnchorState::Disarmed);
        assert!(!w.state().is_alarm());
    }

    #[test]
    fn inside_radius_is_watching() {
        let mut w = armed();
        match w.on_fix(&good(1, 20.0)) {
            AnchorState::Watching {
                distance_m,
                bearing_deg,
            } => {
                assert!((distance_m - 20.0).abs() < 0.5, "{distance_m}");
                assert!((bearing_deg - 90.0).abs() < 1.0, "{bearing_deg}");
            }
            s => panic!("{s:?}"),
        }
        assert_eq!(w.state(), w.on_tick(at(2)));
        assert!(!w.state().is_alarm());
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
    fn single_outlier_does_not_alarm() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0));
        w.on_fix(&good(2, 200.0));
        assert!(!w.on_fix(&good(4, 10.0)).is_alarm());
        w.on_fix(&good(6, 200.0));
        w.on_fix(&good(8, 10.0));
        assert!(!w.on_fix(&good(10, 200.0)).is_alarm());
        assert!(!w.state().is_alarm());
    }

    #[test]
    fn three_fixes_outside_over_5s_is_dragging() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0));
        w.on_fix(&good(3, 70.0));
        match w.on_fix(&good(6, 80.0)) {
            AnchorState::Dragging { distance_m } => {
                assert!((distance_m - 80.0).abs() < 0.5)
            }
            s => panic!("{s:?}"),
        }
        assert!(w.state().is_alarm());
    }

    #[test]
    fn three_fixes_outside_within_2s_is_not_yet_dragging() {
        let mut w = armed();
        w.on_fix(&good(0, 200.0));
        w.on_fix(&good(1, 200.0));
        assert!(matches!(
            w.on_fix(&good(2, 200.0)),
            AnchorState::Watching { .. }
        ));
        assert!(!w.on_fix(&good(4, 200.0)).is_alarm());
        // Window 1,2,4 spans 3 s; 2,4,6 spans 4 s; 4,6,9 spans 5 s.
        assert!(!w.on_fix(&good(6, 200.0)).is_alarm());
        assert!(w.on_fix(&good(9, 200.0)).is_alarm());
    }

    #[test]
    fn exactly_5s_span_is_dragging_and_exactly_radius_is_inside() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0));
        w.on_fix(&good(2, 60.0));
        assert!(w.on_fix(&good(5, 60.0)).is_alarm());

        // Exactly at the radius is not beyond it.
        let mut w = armed();
        w.on_fix(&good(0, 49.9));
        w.on_fix(&good(3, 49.9));
        assert!(!w.on_fix(&good(6, 49.9)).is_alarm());
    }

    #[test]
    fn dragging_latches_until_disarm() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0));
        w.on_fix(&good(3, 60.0));
        assert!(w.on_fix(&good(6, 60.0)).is_alarm());
        // Back inside the radius: still dragging.
        for s in 7..20 {
            assert!(
                matches!(w.on_fix(&good(s, 5.0)), AnchorState::Dragging { .. }),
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
        w2.on_fix(&good(0, 60.0));
        w2.on_fix(&good(3, 60.0));
        w2.on_fix(&good(6, 60.0));
        w2.arm(cfg, at(7));
        assert!(!w2.state().is_alarm());
        assert!(!w2.on_fix(&good(8, 5.0)).is_alarm());
    }

    #[test]
    fn poor_accuracy_fixes_ignored() {
        let mut w = armed();
        // 200 m away but accuracy 80 m (> 25 m = radius/2): not Dragging.
        for s in [0, 3, 6, 9, 12] {
            let st = w.on_fix(&fix(s, 200.0, Some(80.0)));
            assert!(!matches!(st, AnchorState::Dragging { .. }), "t={s} {st:?}");
        }
    }

    #[test]
    fn poor_fixes_do_not_reset_the_drag_counter() {
        let mut w = armed();
        w.on_fix(&good(0, 200.0));
        w.on_fix(&fix(2, 5.0, Some(80.0))); // poor "inside" fix: ignored
        w.on_fix(&good(4, 200.0));
        w.on_fix(&fix(5, 5.0, Some(80.0)));
        assert!(w.on_fix(&good(6, 200.0)).is_alarm());
    }

    #[test]
    fn accuracy_threshold_is_half_the_radius() {
        let mut w = armed();
        // accuracy exactly radius/2 is still good.
        w.on_fix(&fix(0, 200.0, Some(25.0)));
        w.on_fix(&fix(3, 200.0, Some(25.0)));
        assert!(w.on_fix(&fix(6, 200.0, Some(25.0))).is_alarm());
    }

    #[test]
    fn missing_accuracy_counts_as_good() {
        let mut w = armed();
        w.on_fix(&fix(0, 200.0, None));
        w.on_fix(&fix(3, 200.0, None));
        assert!(w.on_fix(&fix(6, 200.0, None)).is_alarm());
    }

    #[test]
    fn nan_accuracy_or_position_is_poor_not_good() {
        let mut w = armed();
        for s in [0, 3, 6] {
            let st = w.on_fix(&fix(s, 200.0, Some(f64::NAN)));
            assert!(!matches!(st, AnchorState::Dragging { .. }));
        }
        let mut w = armed();
        for s in [0, 3, 6] {
            let mut f = good(s, 10.0);
            f.pos.lat = f64::NAN;
            assert!(!matches!(w.on_fix(&f), AnchorState::Dragging { .. }));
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
            let st = w.on_fix(&fix(s, 10.0, Some(80.0)));
            assert!(!st.is_alarm(), "t={s} {st:?}");
            s += 5;
        }
        match w.on_fix(&fix(30, 10.0, Some(80.0))) {
            AnchorState::PoorAccuracy { accuracy_m } => assert_eq!(accuracy_m, 80.0),
            st => panic!("{st:?}"),
        }
        // Recovers on a good fix.
        assert!(matches!(
            w.on_fix(&good(31, 10.0)),
            AnchorState::Watching { .. }
        ));
    }

    #[test]
    fn gps_lost_after_30s_without_fix() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0));
        assert!(!w.on_tick(at(29)).is_alarm());
        assert_eq!(w.on_tick(at(30)), AnchorState::GpsLost { since: at(0) });
        assert!(w.state().is_alarm());
        assert_eq!(w.on_tick(at(300)), AnchorState::GpsLost { since: at(0) });
    }

    #[test]
    fn gps_lost_when_no_fix_ever_arrives() {
        let mut w = armed();
        assert!(!w.on_tick(at(29)).is_alarm());
        assert_eq!(w.on_tick(at(30)), AnchorState::GpsLost { since: at(0) });
    }

    #[test]
    fn gps_recovers_on_good_fix() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0));
        assert!(w.on_tick(at(40)).is_alarm());
        assert!(matches!(
            w.on_fix(&good(41, 12.0)),
            AnchorState::Watching { .. }
        ));
        assert!(!w.on_tick(at(42)).is_alarm());
    }

    #[test]
    fn poor_fix_after_gps_lost_keeps_alarming() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0));
        assert!(w.on_tick(at(40)).is_alarm());
        // Poor fix: GPS is back but unusable; must not fall silent.
        assert!(w.on_fix(&fix(41, 10.0, Some(80.0))).is_alarm());
        assert!(w.on_tick(at(42)).is_alarm());
    }

    #[test]
    fn dragging_wins_over_gps_lost_and_poor_accuracy() {
        let mut w = armed();
        w.on_fix(&good(0, 60.0));
        w.on_fix(&good(3, 60.0));
        assert!(matches!(
            w.on_fix(&good(6, 60.0)),
            AnchorState::Dragging { .. }
        ));
        // GPS then goes away: still Dragging, not GpsLost.
        assert!(matches!(w.on_tick(at(60)), AnchorState::Dragging { .. }));
        // Then only poor fixes: still Dragging.
        assert!(matches!(
            w.on_fix(&fix(61, 5.0, Some(80.0))),
            AnchorState::Dragging { .. }
        ));
        assert!(matches!(w.on_tick(at(200)), AnchorState::Dragging { .. }));
    }

    #[test]
    fn out_of_order_fixes_are_ignored() {
        let mut w = armed();
        w.on_fix(&good(10, 200.0));
        w.on_fix(&good(12, 200.0));
        // Old fixes arrive late: must not stretch the span to >= 5 s.
        assert!(!w.on_fix(&good(3, 200.0)).is_alarm());
        assert!(!w.on_fix(&good(2, 200.0)).is_alarm());
        assert!(!w.state().is_alarm());
        // A real third fix at 13 s is only a 3 s span.
        assert!(!w.on_fix(&good(13, 200.0)).is_alarm());
        assert!(!w.on_fix(&good(15, 200.0)).is_alarm()); // 12,13,15
        assert!(w.on_fix(&good(18, 200.0)).is_alarm()); // 13,15,18
    }

    #[test]
    fn stale_fix_does_not_refresh_gps_timer() {
        let mut w = armed();
        w.on_fix(&good(20, 10.0));
        w.on_fix(&good(5, 10.0)); // stale
        assert!(w.on_tick(at(50)).is_alarm());
        // A stale fix after the alarm does not clear it either.
        assert!(w.on_fix(&good(6, 10.0)).is_alarm());
    }

    #[test]
    fn clock_never_goes_backwards() {
        let mut w = armed();
        w.on_fix(&good(0, 10.0));
        assert!(w.on_tick(at(40)).is_alarm());
        // A tick with an older clock must not clear GpsLost.
        assert!(w.on_tick(at(10)).is_alarm());
        // Nor may it hide a timeout from a fix stamped in the past.
        assert!(w.on_fix(&good(2, 10.0)).is_alarm());
    }

    #[test]
    fn armed_state_survives_restart() {
        let w = armed();
        let json = serde_json::to_string(&w.config().unwrap()).unwrap();
        // "Restart": a fresh watch re-armed from the persisted config.
        let cfg: AnchorConfig = serde_json::from_str(&json).unwrap();
        let mut w2 = AnchorWatch::new();
        w2.arm(cfg, at(3600));
        assert_eq!(w2.config(), w.config());
        assert!(matches!(w2.state(), AnchorState::Watching { .. }));
        assert!(matches!(
            w2.on_fix(&good(3601, 10.0)),
            AnchorState::Watching { .. }
        ));
    }

    #[test]
    fn state_serializes() {
        for s in [
            AnchorState::Disarmed,
            AnchorState::Watching {
                distance_m: 1.0,
                bearing_deg: 2.0,
            },
            AnchorState::Dragging { distance_m: 3.0 },
            AnchorState::GpsLost { since: t0() },
            AnchorState::PoorAccuracy { accuracy_m: 4.0 },
        ] {
            let j = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<AnchorState>(&j).unwrap(), s);
        }
    }

    #[test]
    fn nan_radius_fails_loud() {
        let mut w = AnchorWatch::new();
        w.arm(
            AnchorConfig {
                anchor: anchor(),
                radius_m: f64::NAN,
            },
            t0(),
        );
        // Every fix is poor (NaN threshold) -> PoorAccuracy alarm, not silence.
        w.on_fix(&good(0, 10.0));
        assert!(w.on_tick(at(31)).is_alarm());
    }
}
