// SPDX-License-Identifier: GPL-3.0-or-later
//! Magnetic variation: where the value comes from and how it is used.
//!
//! Nothing magnetic is stored and no alarm or route logic uses it: a
//! `Variation` is only for showing a true bearing as a magnetic one.

use chrono::{DateTime, Duration, Utc};
use dhruva_core::{LatLon, MagZone, WmmModel, decimal_year};
use serde::{Deserialize, Serialize};

/// If the clock and the GPS date differ by more than this, the clock is
/// not believed.
pub(crate) const CLOCK_TRUST: Duration = Duration::days(30);

/// Where the variation comes from. Saved as the `variation` setting.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum VariationSource {
    /// From the magnetic model.
    Auto,
    /// A value the user types (east positive).
    Manual { var_deg: f64 },
}

impl VariationSource {
    /// Finite, and within a half turn.
    pub(crate) fn is_valid(&self) -> bool {
        match self {
            VariationSource::Auto => true,
            VariationSource::Manual { var_deg } => var_deg.is_finite() && var_deg.abs() <= 180.0,
        }
    }
}

/// Where the model in use comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSource {
    /// The one built into Dhruva.
    Bundled,
    /// The user's `WMM.COF` in the data folder.
    File,
}

/// The magnetic model in use.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    /// For example "WMM-2025".
    pub name: String,
    /// Epoch of the coefficients, decimal year.
    pub epoch: f64,
    /// Release date as written in the file.
    pub coef_date: String,
    /// End of the model's five years, decimal year.
    pub valid_to_year: f64,
    pub source: ModelSource,
    /// Why the user's file was not used on start, if it was not.
    pub file_error: Option<String>,
}

impl ModelInfo {
    pub(crate) fn of(model: &WmmModel, source: ModelSource, file_error: Option<String>) -> Self {
        ModelInfo {
            name: model.name().to_string(),
            epoch: model.epoch(),
            coef_date: model.coef_date().to_string(),
            valid_to_year: model.valid_to_year(),
            source,
            file_error,
        }
    }
}

/// The variation at one place and time.
#[derive(Debug, Clone, PartialEq)]
pub struct Variation {
    /// Degrees, east positive.
    pub var_deg: f64,
    /// Change per year, degrees (0 for a manual value).
    pub annual_change_deg: f64,
    pub zone: MagZone,
    /// One-sigma error, degrees (0 for a manual value).
    pub uncertainty_deg: f64,
    /// The user's own value, not the model's.
    pub manual: bool,
    /// The date used is past the model's five years.
    pub expired: bool,
    /// The date used is before the model's epoch: the clock is probably wrong
    /// and no GPS date is known.
    pub date_suspect: bool,
    pub model_name: String,
}

impl Variation {
    /// (true - var) wrapped to [0, 360), as `var_deg` is east positive
    /// ("east is least"); `None` in the blackout zone unless the value is
    /// manual.
    pub fn to_magnetic(&self, true_deg: f64) -> Option<f64> {
        if self.zone == MagZone::Blackout && !self.manual {
            return None;
        }
        let m = (true_deg - self.var_deg).rem_euclid(360.0);
        // rem_euclid can return 360.0 for a tiny negative input.
        Some(if m >= 360.0 { 0.0 } else { m })
    }
}

/// The variation at `at`. `device_time` is the `time` of the latest device
/// fix, if there has been one; `now` is the clock.
pub(crate) fn compute(
    model: &WmmModel,
    source: VariationSource,
    at: LatLon,
    now: DateTime<Utc>,
    device_time: Option<DateTime<Utc>>,
) -> Variation {
    if let VariationSource::Manual { var_deg } = source {
        return Variation {
            var_deg,
            annual_change_deg: 0.0,
            zone: MagZone::Normal,
            uncertainty_deg: 0.0,
            manual: true,
            expired: false,
            date_suspect: false,
            model_name: "Manual".to_string(),
        };
    }
    // The GPS date wins when the clock is far from it.
    let date = match device_time {
        Some(t) if (t - now).abs() > CLOCK_TRUST => t,
        _ => now,
    };
    let year = decimal_year(date);
    let f = model.field(at.lat, at.lon, 0.0, year);
    Variation {
        var_deg: f.var_deg,
        annual_change_deg: f.annual_change_deg,
        zone: f.zone,
        uncertainty_deg: f.uncertainty_deg,
        manual: false,
        expired: year >= model.valid_to_year(),
        date_suspect: year < model.epoch(),
        model_name: model.name().to_string(),
    }
}
