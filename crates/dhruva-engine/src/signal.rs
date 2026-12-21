// SPDX-License-Identifier: GPL-3.0-or-later

//! GPS-loss and poor-accuracy timers shared by the anchor watch and the
//! man-overboard watch.
//!
//! One clock only: the receive time `now` the caller passes in (system
//! time). A fix's own GPS time is never used. If `now` steps backwards,
//! every stored receive time is shifted back by the same step, so elapsed
//! times are kept and the timers keep running. A forward step can raise a
//! false `GpsLost` (loud, never silent).
//!
//! The caller decides what a *good* fix is (the anchor watch uses
//! `radius / 2`, the MOB watch uses 100 m) and passes it to `on_fix`.

use chrono::{DateTime, Duration, Utc};

/// No fix (GPS lost) or no good fix (poor accuracy) for this long raises an alarm.
pub(crate) const SIGNAL_TIMEOUT: Duration = Duration::seconds(30);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Signal {
    Ok,
    GpsLost { since: DateTime<Utc> },
    PoorAccuracy { accuracy_m: f64 },
}

#[derive(Debug, Clone)]
pub(crate) struct SignalWatch {
    /// When the watch started; stands in for a fix that never came.
    started_at: DateTime<Utc>,
    /// Receive time of the latest call (re-based if the system clock stepped back).
    clock: DateTime<Utc>,
    /// Receive time of the newest fix of any quality.
    last_fix: Option<DateTime<Utc>>,
    /// Receive time of the newest good fix.
    last_good: Option<DateTime<Utc>>,
    /// Accuracy of the latest poor fix since the last good one.
    last_poor_accuracy_m: Option<f64>,
}

impl SignalWatch {
    /// Start the timers at `now`, so a GPS that never delivers a fix still alarms.
    pub fn start(now: DateTime<Utc>) -> Self {
        Self {
            started_at: now,
            clock: now,
            last_fix: None,
            last_good: None,
            last_poor_accuracy_m: None,
        }
    }

    /// Move the clock to `now`. On a backward step, shift every stored
    /// receive time back by the step so elapsed durations are unchanged, and
    /// return the step so the caller can shift its own times too.
    pub fn advance(&mut self, now: DateTime<Utc>) -> Option<Duration> {
        let step = (now < self.clock).then(|| self.clock - now);
        if let Some(step) = step {
            self.started_at -= step;
            self.last_fix = self.last_fix.map(|t| t - step);
            self.last_good = self.last_good.map(|t| t - step);
        }
        self.clock = now;
        step
    }

    /// Record a fix received at `now`. Call `advance(now)` first. `good` is
    /// the caller's own verdict. `accuracy_m` is kept for a poor fix; a NaN,
    /// infinite or missing value becomes `f64::MAX`, which keeps the state
    /// JSON-safe.
    pub fn on_fix(&mut self, good: bool, accuracy_m: Option<f64>, now: DateTime<Utc>) {
        debug_assert_eq!(now, self.clock, "call advance(now) before on_fix");
        self.last_fix = Some(now);
        if good {
            self.last_good = Some(now);
            self.last_poor_accuracy_m = None;
        } else {
            self.last_poor_accuracy_m = Some(match accuracy_m {
                Some(a) if a.is_finite() => a,
                _ => f64::MAX,
            });
        }
    }

    /// `GpsLost` first, then `PoorAccuracy`; they cannot both hold.
    pub fn evaluate(&self) -> Signal {
        let heard = self.last_fix.unwrap_or(self.started_at);
        if self.clock - heard >= SIGNAL_TIMEOUT {
            return Signal::GpsLost { since: heard };
        }
        let good = self.last_good.unwrap_or(self.started_at);
        if self.clock - good >= SIGNAL_TIMEOUT {
            return Signal::PoorAccuracy {
                accuracy_m: self.last_poor_accuracy_m.unwrap_or(f64::MAX),
            };
        }
        Signal::Ok
    }

    /// Receive time of the newest good fix.
    #[cfg_attr(not(test), expect(dead_code))] // used by the MOB watch (a later task)
    pub fn last_good(&self) -> Option<DateTime<Utc>> {
        self.last_good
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
    fn fix(w: &mut SignalWatch, good: bool, acc: Option<f64>, s: i64) {
        w.advance(at(s));
        w.on_fix(good, acc, at(s));
    }
    fn tick(w: &mut SignalWatch, s: i64) -> Signal {
        w.advance(at(s));
        w.evaluate()
    }

    #[test]
    fn gps_lost_at_exactly_30s_with_no_fix() {
        let mut w = SignalWatch::start(t0());
        assert_eq!(tick(&mut w, 29), Signal::Ok);
        assert_eq!(tick(&mut w, 30), Signal::GpsLost { since: at(0) });
    }

    #[test]
    fn gps_lost_reports_the_last_fix_time() {
        let mut w = SignalWatch::start(t0());
        fix(&mut w, true, Some(5.0), 4);
        assert_eq!(tick(&mut w, 33), Signal::Ok);
        assert_eq!(tick(&mut w, 34), Signal::GpsLost { since: at(4) });
    }

    #[test]
    fn poor_accuracy_after_30s_of_poor_fixes_reports_the_last_one() {
        let mut w = SignalWatch::start(t0());
        for (s, a) in [(5, 60.0), (15, 70.0), (25, 80.0)] {
            fix(&mut w, false, Some(a), s);
            assert_eq!(w.evaluate(), Signal::Ok, "t={s}");
        }
        fix(&mut w, false, Some(90.0), 30);
        assert_eq!(w.evaluate(), Signal::PoorAccuracy { accuracy_m: 90.0 });
        assert_eq!(w.last_good(), None);
    }

    #[test]
    fn a_good_fix_clears_both() {
        let mut w = SignalWatch::start(t0());
        assert_eq!(tick(&mut w, 40), Signal::GpsLost { since: at(0) });
        fix(&mut w, true, Some(5.0), 41);
        assert_eq!(w.evaluate(), Signal::Ok);
        assert_eq!(w.last_good(), Some(at(41)));

        let mut w = SignalWatch::start(t0());
        fix(&mut w, false, Some(80.0), 10);
        fix(&mut w, false, Some(80.0), 31);
        assert_eq!(w.evaluate(), Signal::PoorAccuracy { accuracy_m: 80.0 });
        fix(&mut w, true, Some(5.0), 32);
        assert_eq!(w.evaluate(), Signal::Ok);
    }

    #[test]
    fn nan_infinite_or_missing_accuracy_is_f64_max() {
        for a in [Some(f64::NAN), Some(f64::INFINITY), None] {
            let mut w = SignalWatch::start(t0());
            fix(&mut w, false, a, 10);
            fix(&mut w, false, a, 31);
            assert_eq!(
                w.evaluate(),
                Signal::PoorAccuracy {
                    accuracy_m: f64::MAX
                },
                "{a:?}"
            );
        }
    }

    #[test]
    fn poor_fixes_keep_gps_alive_but_not_good() {
        let mut w = SignalWatch::start(t0());
        fix(&mut w, true, Some(5.0), 0);
        fix(&mut w, false, Some(80.0), 20);
        // 30 s since the good fix, but only 10 s since any fix.
        assert_eq!(tick(&mut w, 30), Signal::PoorAccuracy { accuracy_m: 80.0 });
        assert_eq!(tick(&mut w, 50), Signal::GpsLost { since: at(20) });
    }

    #[test]
    fn backward_step_keeps_elapsed_times_and_reports_the_step() {
        let hour = Duration::hours(1);
        let mut w = SignalWatch::start(t0());
        fix(&mut w, true, Some(5.0), 0);
        assert_eq!(w.advance(at(10) - hour), Some(hour - Duration::seconds(10)));
        // The step counts as 0 s: GpsLost still needs 30 s in all.
        assert_eq!(w.advance(at(39) - hour), None);
        assert_eq!(w.evaluate(), Signal::Ok);
        w.advance(at(40) - hour);
        assert_eq!(
            w.evaluate(),
            Signal::GpsLost {
                since: at(10) - hour
            }
        );
        // No step when time moves forward or stands still.
        assert_eq!(w.advance(at(40) - hour), None);
    }

    #[test]
    fn backward_step_shifts_last_good() {
        let hour = Duration::hours(1);
        let mut w = SignalWatch::start(t0());
        fix(&mut w, true, Some(5.0), 0);
        // Clock steps back an hour; only poor fixes arrive after that. The step
        // swallows 1 s, so the good fix is 30 s old at t=31.
        let base = |s: i64| at(s) - hour;
        for s in [1, 10, 20, 30] {
            w.advance(base(s));
            w.on_fix(false, Some(80.0), base(s));
        }
        assert_eq!(w.evaluate(), Signal::Ok);
        w.advance(base(31));
        w.on_fix(false, Some(80.0), base(31));
        assert_eq!(w.evaluate(), Signal::PoorAccuracy { accuracy_m: 80.0 });
    }

    #[test]
    fn backward_step_does_not_clear_an_existing_loss() {
        let mut w = SignalWatch::start(t0());
        assert!(matches!(tick(&mut w, 40), Signal::GpsLost { .. }));
        assert!(matches!(tick(&mut w, 10), Signal::GpsLost { .. }));
    }

    #[test]
    fn forward_step_can_raise_gps_lost() {
        let mut w = SignalWatch::start(t0());
        fix(&mut w, true, Some(5.0), 1);
        assert_eq!(tick(&mut w, 2), Signal::Ok);
        assert_eq!(tick(&mut w, 2 + 3600), Signal::GpsLost { since: at(1) });
    }
}
