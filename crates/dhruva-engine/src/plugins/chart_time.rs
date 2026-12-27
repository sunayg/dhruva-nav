// SPDX-License-Identifier: GPL-3.0-or-later

//! The chart time: the moment the chart shows (the time bar's position).
//! Everything that is drawn or read "at a time" without being given one
//! uses it. `None` stored means "now", which follows the clock.

use super::lock;
use crate::engine::Engine;

/// The chart time as the app shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChartTime {
    /// UTC milliseconds: the time chosen, or the clock's time while the
    /// chart is on "now".
    pub utc_ms: i64,
    /// The chart follows the clock.
    pub is_now: bool,
}

impl Engine {
    /// The chart time. A new engine, and one after `set_chart_time(None)`,
    /// is on "now".
    pub fn chart_time(&self) -> ChartTime {
        let stored = self
            .plugin_manager()
            .and_then(|m| *lock(&m.shared.chart_time));
        match stored {
            Some(ms) => ChartTime {
                utc_ms: ms,
                is_now: false,
            },
            None => ChartTime {
                utc_ms: self.plugin_now_ms(),
                is_now: true,
            },
        }
    }

    /// Move the chart time to `Some(utc_ms)`, or back to now with `None`.
    /// Plugins that asked for the `chart-time` kind are told (the latest
    /// change only, if they are slow).
    pub fn set_chart_time(&self, utc_ms: Option<i64>) {
        if let Some(m) = self.plugin_manager() {
            m.set_chart_time(utc_ms);
        }
    }

    /// Set the chart time but send no command to the supervisor, as if the
    /// control queue had been full. Test hook.
    #[doc(hidden)]
    #[cfg(feature = "test-hooks")]
    pub fn plugin_test_set_chart_time_without_command(&self, utc_ms: Option<i64>) {
        if let Some(m) = self.plugin_manager() {
            *lock(&m.shared.chart_time) = utc_ms;
        }
    }

    /// Send the supervisor the chart-time wake-up alone (the value is not
    /// touched). Test hook.
    #[doc(hidden)]
    #[cfg(feature = "test-hooks")]
    pub fn plugin_test_wake_chart_time(&self) {
        if let Some(m) = self.plugin_manager() {
            m.wake_chart_time();
        }
    }

    /// The steps of the time bar: the steps of the plugin layers that are
    /// on ([`plugin_time_steps`](Self::plugin_time_steps)) and the valid
    /// times of every published field, together: sorted, no repeats.
    ///
    /// (Task B3 narrows the fields to the ones that are switched on.)
    pub fn chart_time_steps(&self) -> Vec<i64> {
        let mut all = self.plugin_time_steps();
        if let Some(m) = self.plugin_manager() {
            all.extend(m.fields().valid_times_ms());
        }
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Every value the shown datasets have at a point ("weather here"), at
    /// `time_ms`, or at the chart time with `None`.
    pub fn plugin_field_values_at(
        &self,
        lat_deg: f64,
        lon_deg: f64,
        time_ms: Option<i64>,
    ) -> Result<Vec<super::fields::PointValue>, dhruva_plugin_protocol::HostError> {
        match self.plugin_manager() {
            Some(m) => m
                .fields()
                .values_at(lat_deg, lon_deg, self.chart_ms_or(time_ms)),
            None => Ok(Vec::new()),
        }
    }

    /// The time a call that was given none uses: the chart time.
    pub(super) fn chart_ms_or(&self, given: Option<i64>) -> i64 {
        given.unwrap_or_else(|| self.chart_time().utc_ms)
    }
}
