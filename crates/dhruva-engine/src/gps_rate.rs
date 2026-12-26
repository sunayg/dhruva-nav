// SPDX-License-Identifier: GPL-3.0-or-later

//! How often the device GPS is read, and whether it must keep running with
//! the screen off. The engine decides; the app only applies the answer.

use std::collections::VecDeque;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// The app is on screen.
pub const ON_SCREEN_INTERVAL_MS: u32 = 1000;
/// A man-overboard is active.
pub const MOB_INTERVAL_MS: u32 = 1000;
/// The app is not on screen and nothing needs a faster rate.
pub const OFF_SCREEN_INTERVAL_MS: u32 = 5000;
/// The anchor watch is armed.
pub const ANCHOR_INTERVAL_MS: u32 = 1000;

/// A gap longer than this between device fixes starts the meter again.
const METER_RESET_GAP_S: f64 = 120.0;
/// Receive times kept: 11 times make 10 gaps.
const METER_TIMES: usize = 11;

/// What the engine asks of the GPS source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpsRequest {
    /// Time between fixes, in milliseconds.
    pub interval_ms: u32,
    /// A track records.
    pub recording: bool,
    /// A route is followed.
    pub following: bool,
}

/// The GPS request for the current state. The GPS must keep running with
/// the screen off when `recording || following`; a MOB keeps its own service.
pub fn gps_request(
    app_visible: bool,
    mob_active: bool,
    anchor_armed: bool,
    recording: bool,
    following: bool,
) -> GpsRequest {
    let interval_ms = if app_visible {
        ON_SCREEN_INTERVAL_MS
    } else if mob_active {
        MOB_INTERVAL_MS
    } else if anchor_armed {
        ANCHOR_INTERVAL_MS
    } else {
        OFF_SCREEN_INTERVAL_MS
    };
    GpsRequest {
        interval_ms,
        recording,
        following,
    }
}

/// Measures the time between device fixes (the median of the last gaps).
#[derive(Debug, Default)]
pub struct FixIntervalMeter {
    times: VecDeque<DateTime<Utc>>,
}

impl FixIntervalMeter {
    pub fn new() -> Self {
        Self::default()
    }

    /// A device fix was received at `received_at` (the engine's clock).
    pub fn on_fix(&mut self, received_at: DateTime<Utc>) {
        if let Some(last) = self.times.back() {
            let gap = (received_at - *last).num_milliseconds() as f64 / 1000.0;
            // A clock step back or a long gap starts again.
            if !(0.0..=METER_RESET_GAP_S).contains(&gap) {
                self.times.clear();
            }
        }
        self.times.push_back(received_at);
        while self.times.len() > METER_TIMES {
            self.times.pop_front();
        }
    }

    /// The median gap in seconds; `None` with fewer than two gaps.
    pub fn median_s(&self) -> Option<f64> {
        if self.times.len() < 3 {
            return None;
        }
        let mut gaps: Vec<f64> = self
            .times
            .iter()
            .zip(self.times.iter().skip(1))
            .map(|(a, b)| (*b - *a).num_milliseconds() as f64 / 1000.0)
            .collect();
        gaps.sort_by(|a, b| a.total_cmp(b));
        let n = gaps.len();
        Some(if n % 2 == 1 {
            gaps[n / 2]
        } else {
            (gaps[n / 2 - 1] + gaps[n / 2]) / 2.0
        })
    }

    pub fn reset(&mut self) {
        self.times.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 26, 10, 0, 0).unwrap()
    }

    #[test]
    fn on_screen_is_1s() {
        assert_eq!(
            gps_request(true, false, false, false, false).interval_ms,
            1000
        );
    }

    #[test]
    fn mob_is_1s_off_screen() {
        assert_eq!(
            gps_request(false, true, false, false, false).interval_ms,
            1000
        );
    }

    #[test]
    fn anchor_armed_is_1s_off_screen() {
        assert_eq!(
            gps_request(false, false, true, false, false).interval_ms,
            1000
        );
    }

    #[test]
    fn off_screen_is_5s() {
        assert_eq!(
            gps_request(false, false, false, true, true).interval_ms,
            5000
        );
    }

    #[test]
    fn flags_pass_through() {
        let r = gps_request(true, false, false, true, false);
        assert!(r.recording && !r.following);
        let r = gps_request(false, true, true, false, true);
        assert!(!r.recording && r.following);
    }

    #[test]
    fn median_of_uneven_gaps() {
        let mut m = FixIntervalMeter::new();
        let mut t = t0();
        m.on_fix(t);
        for g in [1, 1, 5, 1, 1] {
            t += Duration::seconds(g);
            m.on_fix(t);
        }
        assert_eq!(m.median_s(), Some(1.0));
    }

    #[test]
    fn two_gaps_needed() {
        let mut m = FixIntervalMeter::new();
        assert_eq!(m.median_s(), None);
        m.on_fix(t0());
        m.on_fix(t0() + Duration::seconds(1));
        assert_eq!(m.median_s(), None);
        m.on_fix(t0() + Duration::seconds(2));
        assert_eq!(m.median_s(), Some(1.0));
    }

    #[test]
    fn big_gap_resets() {
        let mut m = FixIntervalMeter::new();
        let mut t = t0();
        for _ in 0..5 {
            m.on_fix(t);
            t += Duration::seconds(1);
        }
        assert!(m.median_s().is_some());
        t += Duration::seconds(130);
        m.on_fix(t);
        assert_eq!(m.median_s(), None);
        m.on_fix(t + Duration::seconds(2));
        assert_eq!(m.median_s(), None);
        m.on_fix(t + Duration::seconds(4));
        assert_eq!(m.median_s(), Some(2.0));
    }

    #[test]
    fn clock_step_back_resets_without_panic() {
        let mut m = FixIntervalMeter::new();
        m.on_fix(t0());
        m.on_fix(t0() - Duration::seconds(50));
        assert_eq!(m.median_s(), None);
    }
}
