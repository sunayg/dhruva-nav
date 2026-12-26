// SPDX-License-Identifier: GPL-3.0-or-later

//! Smooth speed and course for display only (issue #151).
//!
//! Raw fixes still feed the anchor watch, MOB marks, route following and
//! the track. Only what the screen shows goes through here.
//!
//! Speed is an exponential average. Course is the average of velocity
//! vectors (so 359° and 1° average to north, and a slow fix counts less
//! than a fast one), shown only while the smoothed speed says the boat is
//! really moving.

use crate::position::PositionFix;
use serde::{Deserialize, Serialize};

/// Smoothing time constant.
pub const TAU_S: f64 = 4.0;
/// Time constant while the boat turns.
pub const FAST_TAU_S: f64 = 1.0;
/// A fix this far from the shown course counts as "off".
pub const TURN_OFF_DEG: f64 = 30.0;
/// Fixes in a row that are off before the catch-up starts.
pub const TURN_FIXES: u32 = 3;
/// Back within this of the shown course ends the catch-up.
pub const TURN_BACK_DEG: f64 = 10.0;
/// Course is hidden below this smoothed speed.
pub const COG_HIDE_BELOW_KN: f64 = 0.5;
/// Course is shown again above this smoothed speed.
pub const COG_SHOW_ABOVE_KN: f64 = 0.8;
/// A longer wait between fixes starts the smoothing fresh.
pub const GAP_S: f64 = 10.0;

/// What the screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Motion {
    /// Smoothed speed.
    pub sog_kn: Option<f64>,
    /// Smoothed course; `None` below the speed gate.
    pub cog_deg: Option<f64>,
    /// Last course shown, kept while `cog_deg` is `None` (boat icon).
    pub last_cog_deg: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct MotionSmoother {
    last_time: Option<chrono::DateTime<chrono::Utc>>,
    sog_kn: Option<f64>,
    /// Smoothed velocity vector (east, north), kn.
    vec: Option<(f64, f64)>,
    /// Course from the vector, 0–360.
    course_deg: Option<f64>,
    turning: bool,
    off_count: u32,
    course_visible: bool,
    last_cog_deg: Option<f64>,
    current: Motion,
}

fn circ_dist_deg(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

impl MotionSmoother {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget everything.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn current(&self) -> Motion {
        self.current
    }

    #[cfg(test)]
    pub(crate) fn turning(&self) -> bool {
        self.turning
    }

    pub fn update(&mut self, fix: &PositionFix) -> Motion {
        let raw_sog = fix.sog_kn.filter(|s| s.is_finite() && *s >= 0.0);
        let raw_cog = fix
            .cog_deg
            .filter(|c| c.is_finite() && (0.0..=360.0).contains(c))
            .map(|c| c.rem_euclid(360.0));

        let dt_s = self
            .last_time
            .map(|t| (fix.time - t).num_milliseconds() as f64 / 1000.0);
        match dt_s {
            Some(0.0) => return self.current,
            Some(dt) if (0.0..=GAP_S).contains(&dt) => self.smooth(dt, raw_sog, raw_cog),
            _ => self.start_fresh(raw_sog, raw_cog),
        }
        self.last_time = Some(fix.time);
        self.publish();
        self.current
    }

    fn start_fresh(&mut self, raw_sog: Option<f64>, raw_cog: Option<f64>) {
        self.sog_kn = raw_sog;
        self.vec = raw_cog.map(|c| vector(c, raw_sog.unwrap_or(1.0)));
        self.course_deg = raw_cog;
        self.turning = false;
        self.off_count = 0;
        self.course_visible = raw_sog.is_none_or(|s| s >= COG_SHOW_ABOVE_KN);
    }

    fn smooth(&mut self, dt_s: f64, raw_sog: Option<f64>, raw_cog: Option<f64>) {
        // Turn detection looks at the course shown before this fix.
        if let (Some(raw), Some(shown)) = (raw_cog, self.course_deg) {
            let off = circ_dist_deg(raw, shown);
            if off > TURN_OFF_DEG {
                self.off_count += 1;
                if self.off_count >= TURN_FIXES {
                    self.turning = true;
                }
            } else {
                self.off_count = 0;
                if off <= TURN_BACK_DEG {
                    self.turning = false;
                }
            }
        }
        let tau = if self.turning { FAST_TAU_S } else { TAU_S };
        let k = 1.0 - (-dt_s / tau).exp();

        if let Some(raw) = raw_sog {
            self.sog_kn = Some(match self.sog_kn {
                Some(s) => s + k * (raw - s),
                None => raw,
            });
        }
        if let Some(raw) = raw_cog {
            let (rx, ry) = vector(raw, raw_sog.unwrap_or(1.0));
            let (vx, vy) = match self.vec {
                Some((vx, vy)) => (vx + k * (rx - vx), vy + k * (ry - vy)),
                None => (rx, ry),
            };
            self.vec = Some((vx, vy));
            // A vector that has shrunk to nothing has no direction: keep
            // the course shown before.
            if vx.hypot(vy) > 1e-9 {
                self.course_deg = Some(vx.atan2(vy).to_degrees().rem_euclid(360.0));
            } else if self.course_deg.is_none() {
                self.course_deg = Some(raw);
            }
        }
    }

    fn publish(&mut self) {
        if let Some(s) = self.sog_kn {
            if s < COG_HIDE_BELOW_KN {
                self.course_visible = false;
            } else if s > COG_SHOW_ABOVE_KN {
                self.course_visible = true;
            }
        } else {
            self.course_visible = true;
        }
        let cog_deg = if self.course_visible {
            self.course_deg
        } else {
            None
        };
        if cog_deg.is_some() {
            self.last_cog_deg = cog_deg;
        }
        self.current = Motion {
            sog_kn: self.sog_kn,
            cog_deg,
            last_cog_deg: self.last_cog_deg,
        };
    }
}

/// Velocity vector (east, north) of `weight_kn` on `cog_deg`.
fn vector(cog_deg: f64, weight_kn: f64) -> (f64, f64) {
    let r = cog_deg.to_radians();
    (weight_kn * r.sin(), weight_kn * r.cos())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::{FixSource, PositionFix};
    use chrono::{TimeZone, Utc};
    use dhruva_core::LatLon;

    /// Small seeded generator: the crate has no `rand`.
    struct Lcg(u64);

    impl Lcg {
        fn next_f64(&mut self) -> f64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
        }
        /// Uniform in -a..a.
        fn spread(&mut self, a: f64) -> f64 {
            (self.next_f64() * 2.0 - 1.0) * a
        }
    }

    fn fix_ms(t_ms: i64, sog: Option<f64>, cog: Option<f64>) -> PositionFix {
        PositionFix {
            pos: LatLon { lat: 0.0, lon: 0.0 },
            sog_kn: sog,
            cog_deg: cog,
            accuracy_m: Some(5.0),
            time: Utc.timestamp_millis_opt(1_700_000_000_000 + t_ms).unwrap(),
            source: FixSource::Device,
        }
    }

    fn fix(t_s: i64, sog: f64, cog: f64) -> PositionFix {
        fix_ms(t_s * 1000, Some(sog), Some(cog))
    }

    fn dist(a: f64, b: f64) -> f64 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    #[test]
    fn noisy_steady_course_is_calm() {
        for seed in 1..=10 {
            let mut rng = Lcg(seed);
            let mut s = MotionSmoother::new();
            let mut raw_prev = 90.0;
            let mut shown_prev = 90.0;
            let (mut raw_sum, mut shown_sum, mut err_sum, mut n) = (0.0, 0.0, 0.0, 0);
            for i in 0..300 {
                let raw = 90.0 + rng.spread(20.0);
                let m = s.update(&fix(i, 6.0 + rng.spread(0.5), raw));
                let shown = m.cog_deg.expect("course shown at 6 kn");
                if i >= 10 {
                    assert!(dist(shown, 90.0) < 15.0, "seed {seed} fix {i}: cog {shown}");
                    assert!(
                        (m.sog_kn.unwrap() - 6.0).abs() < 0.4,
                        "seed {seed} fix {i}: sog {:?}",
                        m.sog_kn
                    );
                    raw_sum += dist(raw, raw_prev);
                    shown_sum += dist(shown, shown_prev);
                    err_sum += dist(shown, 90.0);
                    n += 1;
                }
                raw_prev = raw;
                shown_prev = shown;
            }
            let n = n as f64;
            let (raw_mean, shown_mean) = (raw_sum / n, shown_sum / n);
            assert!(
                shown_mean < raw_mean / 3.0,
                "seed {seed}: {shown_mean} vs {raw_mean}"
            );
            assert!(err_sum / n < 5.0, "seed {seed}: mean error {}", err_sum / n);
        }
    }

    #[test]
    fn wrap_359_1_stays_north() {
        let mut s = MotionSmoother::new();
        let raws = [358.0, 2.0, 359.0, 1.0];
        for i in 0..40 {
            let m = s.update(&fix(i, 5.0, raws[i as usize % 4]));
            let c = m.cog_deg.unwrap();
            assert!(dist(c, 0.0) <= 3.0, "fix {i}: {c}");
            assert!(dist(c, 180.0) > 90.0);
        }
    }

    #[test]
    fn stop_blanks_course_with_hysteresis() {
        let mut rng = Lcg(7);
        let mut s = MotionSmoother::new();
        let mut t = 0;
        for _ in 0..20 {
            s.update(&fix(t, 5.0, 45.0));
            t += 1;
        }
        let mut hidden = false;
        let mut check = |m: Motion| {
            if m.sog_kn.unwrap() < 0.5 {
                hidden = true;
            }
            if hidden {
                assert!(m.cog_deg.is_none(), "sog {:?}", m.sog_kn);
            }
        };
        for i in 1..=10 {
            check(s.update(&fix(t, 5.0 - 0.5 * i as f64, 45.0)));
            t += 1;
        }
        let mut last = Motion::default();
        for _ in 0..120 {
            last = s.update(&fix(t, rng.next_f64() * 0.2, rng.next_f64() * 360.0));
            check(last);
            t += 1;
        }
        assert!(hidden, "course was never hidden");
        assert!(last.cog_deg.is_none());
        assert!(dist(last.last_cog_deg.unwrap(), 45.0) < 5.0);
        assert!(last.sog_kn.unwrap() < 0.25);

        // Speeding up: the course stays hidden until smoothed SOG passes 0.8.
        let mut shown_again = false;
        for i in 0..60 {
            let m = s.update(&fix(t, 0.1 * i as f64, 200.0));
            t += 1;
            if m.sog_kn.unwrap() <= 0.8 && !shown_again {
                assert!(m.cog_deg.is_none(), "sog {:?}", m.sog_kn);
            }
            if m.cog_deg.is_some() {
                assert!(m.sog_kn.unwrap() > 0.8);
                shown_again = true;
            }
        }
        assert!(shown_again);
    }

    #[test]
    fn tack_catches_up() {
        let mut rng = Lcg(3);
        let mut s = MotionSmoother::new();
        let mut t = 0;
        for _ in 0..20 {
            s.update(&fix(t, 6.0, 45.0 + rng.spread(10.0)));
            t += 1;
        }
        for i in 1..=10 {
            let raw = (45.0 - 9.0 * i as f64 + rng.spread(10.0)).rem_euclid(360.0);
            s.update(&fix(t, 6.0, raw));
            t += 1;
        }
        let mut caught = false;
        for _ in 0..5 {
            let m = s.update(&fix(t, 6.0, 315.0 + rng.spread(10.0)));
            t += 1;
            caught |= dist(m.cog_deg.unwrap(), 315.0) <= 10.0;
        }
        assert!(caught, "not on the new course 5 fixes after the turn");
    }

    #[test]
    fn noise_never_triggers_catch_up() {
        for seed in 1..=10 {
            let mut rng = Lcg(seed);
            let mut s = MotionSmoother::new();
            for i in 0..300 {
                s.update(&fix(i, 6.0 + rng.spread(0.5), 90.0 + rng.spread(20.0)));
                assert!(!s.turning(), "seed {seed}: turning at fix {i}");
            }
        }
    }

    #[test]
    fn same_lag_at_1hz_and_5hz() {
        fn run(per_s: i64) -> Vec<f64> {
            let mut s = MotionSmoother::new();
            let mut out = Vec::new();
            for i in 0..=(40 * per_s) {
                let t_ms = i * 1000 / per_s;
                let raw = 90.0 + 3.0 * ((t_ms as f64 / 1000.0) - 20.0).max(0.0);
                let m = s.update(&fix_ms(t_ms, Some(5.0), Some(raw)));
                if t_ms % 1000 == 0 {
                    out.push(m.cog_deg.unwrap());
                }
            }
            out
        }
        let (a, b) = (run(1), run(5));
        assert_eq!(a.len(), b.len());
        for (sec, (x, y)) in a.iter().zip(&b).enumerate() {
            assert!(dist(*x, *y) < 2.0, "second {sec}: {x} vs {y}");
        }
    }

    #[test]
    fn gap_starts_fresh() {
        let mut s = MotionSmoother::new();
        for i in 0..10 {
            s.update(&fix(i, 5.0, 90.0));
        }
        let m = s.update(&fix(9 + 15, 4.0, 180.0));
        assert!(dist(m.cog_deg.unwrap(), 180.0) < 1e-6);
        assert!((m.sog_kn.unwrap() - 4.0).abs() < 1e-9);
    }

    #[test]
    fn clock_step_back_starts_fresh() {
        let mut s = MotionSmoother::new();
        for i in 0..10 {
            s.update(&fix(i, 5.0, 90.0));
        }
        let m = s.update(&fix(9 - 5, 4.0, 200.0));
        assert!(dist(m.cog_deg.unwrap(), 200.0) < 1e-6);
        assert!((m.sog_kn.unwrap() - 4.0).abs() < 1e-9);
        assert!(m.sog_kn.unwrap().is_finite() && m.cog_deg.unwrap().is_finite());
        // It carries on from the new time.
        let m = s.update(&fix(9 - 4, 4.0, 200.0));
        assert!(dist(m.cog_deg.unwrap(), 200.0) < 1e-6);
    }

    #[test]
    fn duplicate_time_is_ignored() {
        let mut s = MotionSmoother::new();
        for i in 0..5 {
            s.update(&fix(i, 5.0, 90.0));
        }
        let first = s.update(&fix(5, 5.0, 90.0));
        let second = s.update(&fix(5, 1.0, 270.0));
        assert_eq!(first, second);
        assert_eq!(s.current(), first);
    }

    #[test]
    fn speed_without_bearing_keeps_course() {
        let mut s = MotionSmoother::new();
        for i in 0..10 {
            s.update(&fix(i, 3.0, 90.0));
        }
        for i in 10..15 {
            let m = s.update(&fix_ms(i * 1000, Some(3.0), None));
            let c = m.cog_deg.expect("course kept at 3 kn");
            assert!(dist(c, 90.0) < 1.0, "fix {i}: {c}");
            assert!(dist(m.last_cog_deg.unwrap(), 90.0) < 1.0);
        }
    }

    #[test]
    fn bad_input_never_feeds() {
        let mut s = MotionSmoother::new();
        for i in 0..5 {
            s.update(&fix(i, 5.0, 90.0));
        }
        let before = s.current();
        let bad = [
            (Some(f64::NAN), Some(f64::NAN)),
            (Some(f64::INFINITY), Some(f64::NEG_INFINITY)),
            (Some(-1.0), Some(400.0)),
            (Some(-0.5), Some(-10.0)),
        ];
        for (i, (sog, cog)) in bad.into_iter().enumerate() {
            let m = s.update(&fix_ms((5 + i as i64) * 1000, sog, cog));
            assert_eq!(m, before);
            assert_eq!(s.current(), before);
            assert!(m.sog_kn.unwrap().is_finite() && m.cog_deg.unwrap().is_finite());
        }
    }

    #[test]
    fn simulator_values_pass_through() {
        let mut s = MotionSmoother::new();
        for i in 0..20 {
            let m = s.update(&fix(i, 6.0, 123.0));
            assert!((m.sog_kn.unwrap() - 6.0).abs() < 1e-9);
            assert!((m.cog_deg.unwrap() - 123.0).abs() < 1e-9);
        }
    }
}
