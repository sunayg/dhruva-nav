// SPDX-License-Identifier: GPL-3.0-or-later
//! Prediction of reference stations: the harmonic sum with XTide's blending
//! over New Year.
//!
//! The blending (`blend_weight`, the one hour window and the way two years'
//! sums are mixed) and the knots² square root are ported from XTide through
//! OpenCPN's `tcmgr.cpp` (`blend_tide`, `blend_weight`, `BOGUS_amplitude`).
//! That code is GPL v2 or later:
//!   Copyright (C) 1997 David Flater (XTide, libtcd).
//!   Copyright (C) David S. Register and the OpenCPN authors.
//! Jean-Pierre Lapointe's algorithm is the basis of XTide's blending
//! function. This file is a Rust port, with a closed-form slope added.

use std::sync::Arc;

use crate::error::TideError;
use crate::events::Event;
use crate::station::{Constants, StationDetail, StationKind, StationRecord, Units};
use crate::tables::Tables;

/// Metres in a foot.
const M_PER_FT: f64 = 0.3048;
/// Half-width of the blend around New Year, seconds (XTide `TIDE_BLEND_TIME`).
const BLEND_S: f64 = 3600.0;
/// Constituents slower than this (rad/s) make up XTide's "mean level".
const LONG_PERIOD_RAD_S: f64 = 6e-6;
/// Years of terms kept per predictor.
const CACHE_YEARS: usize = 4;

/// A tide or current curve of one station.
pub trait Curve {
    fn kind(&self) -> StationKind;
    /// Metres (tides) or knots (currents, + flood) at unix time `t_s`.
    fn value(&mut self, t_s: i64) -> Result<f64, TideError>;
    /// Rate of change per second, in the unit of `value`.
    fn slope(&mut self, t_s: i64) -> Result<f64, TideError>;
    /// Events inside `[from_s, to_s)`, sorted. The default scans the curve
    /// (`find_events`); a subordinate station overrides it.
    fn events(&mut self, from_s: i64, to_s: i64) -> Result<Vec<Event>, TideError> {
        crate::events::scan_events(self, from_s, to_s)
    }
}

/// Per-constituent terms of one year: A·f, phase offset (rad), ω (rad/s).
#[derive(Debug, Clone)]
struct YearTerms {
    year: i32,
    /// 1 Jan 00:00 UTC of `year`, unix seconds.
    start_s: i64,
    amp_f: Vec<f64>,
    phase_rad: Vec<f64>,
}

#[derive(Debug)]
pub struct ReferencePredictor {
    tables: Arc<Tables>,
    constants: Arc<Constants>,
    kind: StationKind,
    units: Units,
    datum_offset: f64,
    meridian_s: f64,
    omega_rad_s: Vec<f64>,
    cache: Vec<YearTerms>,
}

impl ReferencePredictor {
    /// Fails if the station is not a reference station, or its constants do
    /// not match the tables.
    pub fn new(
        tables: Arc<Tables>,
        station: &StationRecord,
        constants: Arc<Constants>,
    ) -> Result<Self, TideError> {
        let StationDetail::Reference {
            datum_offset,
            meridian_s,
        } = station.detail
        else {
            return Err(TideError::InvalidInput(format!(
                "{} is not a reference station",
                station.name
            )));
        };
        let n = tables.constituents.len();
        if constants.amplitude.len() != n || constants.phase_deg.len() != n {
            return Err(TideError::InvalidInput(format!(
                "{} has {} constants for {} constituents",
                station.name,
                constants.amplitude.len().min(constants.phase_deg.len()),
                n
            )));
        }
        let omega_rad_s = tables
            .constituents
            .iter()
            .map(|c| c.speed_deg_per_hr.to_radians() / 3600.0)
            .collect();
        Ok(Self {
            tables,
            constants,
            kind: station.kind,
            units: station.units,
            datum_offset,
            meridian_s: f64::from(meridian_s),
            omega_rad_s,
            cache: Vec::new(),
        })
    }

    /// Terms for `year`, cached. Errors if the tables do not cover it.
    fn terms(&mut self, year: i32) -> Result<usize, TideError> {
        if let Some(i) = self.cache.iter().position(|t| t.year == year) {
            return Ok(i);
        }
        let n = self.omega_rad_s.len();
        let mut amp_f = Vec::with_capacity(n);
        let mut phase_rad = Vec::with_capacity(n);
        for c in 0..n {
            let f = self.tables.node_factor(c, year)?;
            let eq = self.tables.equilibrium_deg(c, year)?;
            amp_f.push(self.constants.amplitude[c] * f);
            phase_rad.push((eq - self.constants.phase_deg[c]).to_radians());
        }
        if self.cache.len() >= CACHE_YEARS {
            self.cache.remove(0);
        }
        self.cache.push(YearTerms {
            year,
            start_s: year_start_s(year),
            amp_f,
            phase_rad,
        });
        Ok(self.cache.len() - 1)
    }

    /// Harmonic sum and its derivative (per second), station units, with
    /// one year's coefficients.
    fn sum_for_year(&mut self, year: i32, t_s: i64) -> Result<(f64, f64), TideError> {
        let i = self.terms(year)?;
        let terms = &self.cache[i];
        let dt = (t_s - terms.start_s) as f64 + self.meridian_s;
        let (mut s, mut ds) = (0.0, 0.0);
        for ((a, p), w) in terms
            .amp_f
            .iter()
            .zip(&terms.phase_rad)
            .zip(&self.omega_rad_s)
        {
            let (sin, cos) = (w * dt + p).sin_cos();
            s += a * cos;
            ds -= a * w * sin;
        }
        Ok((s, ds))
    }

    /// Harmonic sum and derivative, blended with the neighbouring year
    /// within one hour of New Year.
    fn blended(&mut self, t_s: i64) -> Result<(f64, f64), TideError> {
        let year = year_of(t_s);
        let years = self.tables.years();
        if !years.contains(&year) {
            return Err(TideError::YearOutOfRange { year });
        }
        let this = self.sum_for_year(year, t_s)?;
        let since = t_s - year_start_s(year);
        let until = year_start_s(year + 1) - t_s;
        let (other_year, x) = if since as f64 <= BLEND_S && years.contains(&(year - 1)) {
            (year - 1, since as f64 / BLEND_S)
        } else if until as f64 <= BLEND_S && years.contains(&(year + 1)) {
            (year + 1, -(until as f64) / BLEND_S)
        } else {
            return Ok(this);
        };
        let other = self.sum_for_year(other_year, t_s)?;
        // `left` is the earlier year, `right` the later one.
        let (left, right) = if other_year < year {
            (other, this)
        } else {
            (this, other)
        };
        let w = blend_weight(x, 0);
        let dw = blend_weight(x, 1) / BLEND_S;
        let value = left.0 + w * (right.0 - left.0);
        let slope = left.1 + w * (right.1 - left.1) + dw * (right.0 - left.0);
        Ok((value, slope))
    }
}

impl ReferencePredictor {
    /// XTide's `time2tide`, denormalized: the blended harmonic sum in the
    /// station's units, without the datum offset.
    pub(crate) fn sum(&mut self, t_s: i64) -> Result<f64, TideError> {
        Ok(self.blended(t_s)?.0)
    }

    /// XTide's `time2mean`, denormalized: the sum of the long-period
    /// constituents only (speed under 6e-6 rad/s), with the coefficients of
    /// the year of `t_s` and no blending over New Year.
    pub(crate) fn mean_sum(&mut self, t_s: i64) -> Result<f64, TideError> {
        let year = year_of(t_s);
        if !self.tables.years().contains(&year) {
            return Err(TideError::YearOutOfRange { year });
        }
        let i = self.terms(year)?;
        let terms = &self.cache[i];
        let dt = (t_s - terms.start_s) as f64 + self.meridian_s;
        Ok(terms
            .amp_f
            .iter()
            .zip(&terms.phase_rad)
            .zip(&self.omega_rad_s)
            .filter(|(_, w)| **w < LONG_PERIOD_RAD_S)
            .map(|((a, p), w)| a * (w * dt + p).cos())
            .sum())
    }

    /// The station's datum offset, in its own units.
    pub(crate) fn datum_offset(&self) -> f64 {
        self.datum_offset
    }
}

impl Curve for ReferencePredictor {
    fn kind(&self) -> StationKind {
        self.kind
    }

    fn value(&mut self, t_s: i64) -> Result<f64, TideError> {
        let (s, _) = self.blended(t_s)?;
        Ok(match self.units {
            Units::Metres | Units::Knots => s + self.datum_offset,
            Units::Feet => (s + self.datum_offset) * M_PER_FT,
            Units::KnotsSquared => s.signum() * s.abs().sqrt() + self.datum_offset,
        })
    }

    fn slope(&mut self, t_s: i64) -> Result<f64, TideError> {
        let (s, ds) = self.blended(t_s)?;
        Ok(match self.units {
            Units::Metres | Units::Knots => ds,
            Units::Feet => ds * M_PER_FT,
            // d/dt of sign(s)·√|s| is s' / (2√|s|); it is unbounded at s = 0,
            // so the root is floored to keep the answer finite.
            Units::KnotsSquared => ds / (2.0 * s.abs().sqrt().max(1e-6)),
        })
    }
}

/// XTide's blending weight w(x) (`deriv` 0) or w'(x) (`deriv` 1): 0 for
/// x ≤ −1, 1 for x ≥ 1, smooth in between.
fn blend_weight(x: f64, deriv: u32) -> f64 {
    let x2 = x * x;
    if x2 >= 1.0 {
        return if deriv == 0 && x > 0.0 { 1.0 } else { 0.0 };
    }
    match deriv {
        0 => ((3.0 * x2 - 10.0) * x2 + 15.0) * x / 16.0 + 0.5,
        _ => ((x2 - 2.0) * x2 + 1.0) * (15.0 / 16.0),
    }
}

/// Days since 1970-01-01 of a Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 1 January 00:00 UTC of `year`, unix seconds.
fn year_start_s(year: i32) -> i64 {
    days_from_civil(i64::from(year), 1, 1) * 86_400
}

/// UTC year of a unix time.
fn year_of(t_s: i64) -> i32 {
    // Civil-from-days (Howard Hinnant), year part only.
    let z = t_s.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    i32::try_from(y).unwrap_or(if y < 0 { i32::MIN } else { i32::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn year_helpers() {
        assert_eq!(year_of(0), 1970);
        assert_eq!(year_of(-1), 1969);
        assert_eq!(year_start_s(2027), 1_798_761_600);
        assert_eq!(year_of(1_798_761_600 - 1), 2026);
        assert_eq!(year_of(1_798_761_600), 2027);
        assert_eq!(year_of(i64::MAX), i32::MAX);
        assert_eq!(year_of(i64::MIN), i32::MIN);
    }

    #[test]
    fn weight_edges() {
        assert_eq!(blend_weight(-1.0, 0), 0.0);
        assert_eq!(blend_weight(1.0, 0), 1.0);
        assert!((blend_weight(0.0, 0) - 0.5).abs() < 1e-12);
    }
}
