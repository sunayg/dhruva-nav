// SPDX-License-Identifier: GPL-3.0-or-later
//! Subordinate stations: a reference station's curve with time and height
//! offsets, by XTide's method.
//!
//! The method is ported from XTide through OpenCPN's `tcmgr.cpp`
//! (`time2asecondary`, `time2mean`, `next_big_event`). That code is GPL v2 or
//! later:
//!   Copyright (C) 1997 David Flater (XTide, libtcd).
//!   Copyright (C) David S. Register and the OpenCPN authors.
//! The algorithm is by Jean-Pierre Lapointe, as interpreted and implemented
//! by David Flater.
//!
//! Differences from the C code:
//! - OpenCPN works in the station's local time and shifts every time by
//!   `station_tz_offset`. Here every time is UTC and the reference predictor
//!   already adds the file's meridian offset (the zone the constants were
//!   made in), so there is no shift.
//! - `lowtime`, `hightime`, `lowlvl` and `highlvl` were function statics, shared
//!   by every station; here they are fields of each predictor.
//! - Errors (a year outside the tables) are returned, and the search for a
//!   high or low water is capped so a flat curve cannot loop for ever.
//! - Heights are not normalised: the ratios in the algorithm do not depend on
//!   the scale.

use std::sync::Arc;

use crate::error::TideError;
use crate::events::{Event, EventKind, find_events};
use crate::predict::{Curve, ReferencePredictor};
use crate::station::{Constants, Offsets, StationDetail, StationKind, StationRecord, Units};
use crate::tables::Tables;

/// Metres in a foot.
const M_PER_FT: f64 = 0.3048;
/// Half-width of the window for the highest high and lowest low, seconds
/// (`intervalwidth` 15 hours).
const INTERVAL_S: i64 = 15 * 3600;
/// How far the extremes may go stale before they are forced to be redone.
const STRETCH: i64 = 3;
/// Half the step used for the slope, seconds.
const SLOPE_HALF_S: i64 = 30;

/// A subordinate station: the curve of its reference with XTide's offsets.
///
/// `events` follow the offset method, as NOAA and XTide publish them: the
/// reference's events moved by the time offsets, with the height offsets
/// applied. The curve between them is the Lapointe/Flater interpolation, so a
/// marker may sit slightly off the curve. Slack water is taken from the zero
/// crossings of the curve.
#[derive(Debug)]
pub struct SubordinatePredictor {
    reference: ReferencePredictor,
    kind: StationKind,
    units: Units,
    /// The reference is a knots² current: its sums are squares.
    squared: bool,
    high_time_s: i64,
    low_time_s: i64,
    high_add: f64,
    high_mul: f64,
    low_add: f64,
    low_mul: f64,
    /// Time and normal level of the lowest low and highest high found.
    low: Option<(i64, f64)>,
    high: Option<(i64, f64)>,
}

impl SubordinatePredictor {
    /// `units` are the subordinate's own; the offsets are in them (feet for
    /// a tide station in feet), and the curve is in metres or knots.
    pub fn new(
        reference: ReferencePredictor,
        reference_record: &StationRecord,
        offsets: Offsets,
        units: Units,
    ) -> Self {
        // Offsets of a knots² reference are in knots and are squared, as
        // OpenCPN does, because the algorithm works on the squared level.
        let squared = reference_record.units == Units::KnotsSquared;
        let sq = |x: f64| if squared { x * x } else { x };
        Self {
            kind: reference_record.kind,
            reference,
            units,
            squared,
            high_time_s: i64::from(offsets.high_time_min) * 60,
            low_time_s: i64::from(offsets.low_time_min) * 60,
            high_add: sq(offsets.high_add),
            high_mul: offsets.high_mul,
            low_add: sq(offsets.low_add),
            low_mul: offsets.low_mul,
            low: None,
            high: None,
        }
    }

    /// The reference's level at `t_s` in station units, like `time2atide`:
    /// the harmonic sum (square-rooted for knots²) plus the datum.
    fn atide(&mut self, t_s: i64) -> Result<f64, TideError> {
        let s = self.reference.sum(t_s)?;
        Ok(self.denormal(s))
    }

    fn denormal(&self, sum: f64) -> f64 {
        let level = if self.squared {
            sum.signum() * sum.abs().sqrt()
        } else {
            sum
        };
        level + self.reference.datum_offset()
    }

    /// `next_big_event`: step on from `*tm` by minutes until the reference
    /// curve turns round, then back up to just before the turn. Returns
    /// false if there is none within a cap, as for a flat curve.
    fn next_big_event(&mut self, tm: &mut i64) -> Result<bool, TideError> {
        let cap = *tm + 3 * INTERVAL_S;
        let mut p = self.atide(*tm)?;
        *tm += 60;
        let mut q = self.atide(*tm)?;
        *tm += 60;
        let rising = p < q;
        loop {
            if (rising && q < p) || (!rising && p < q) {
                // Back up over the two steps (one for the minute the turn
                // was seen in), as XTide does.
                *tm -= 120;
                return Ok(true);
            }
            if *tm > cap {
                return Ok(false);
            }
            p = q;
            q = self.atide(*tm)?;
            *tm += 60;
        }
    }

    /// Redo the extreme (`want_low`: lowest low; else highest high) of the
    /// reference's normal level in the window around `t0`.
    fn find_extreme(&mut self, t0: i64, want_low: bool) -> Result<(i64, f64), TideError> {
        let mut tt = t0 - INTERVAL_S;
        self.next_big_event(&mut tt)?;
        let mut best = (tt, self.reference.sum(tt)?);
        while tt < t0 + INTERVAL_S {
            self.next_big_event(&mut tt)?;
            let tl = self.reference.sum(tt)?;
            let better = if want_low { tl < best.1 } else { tl > best.1 };
            if better && tt < t0 + INTERVAL_S {
                best = (tt, tl);
            }
        }
        Ok(best)
    }

    /// `time2asecondary`: the corrected level at `t_s`, in station units.
    fn level(&mut self, t_s: i64) -> Result<f64, TideError> {
        // Initial guess: the average of the two time offsets.
        let mut t = t_s - (self.high_time_s + self.low_time_s) / 2;
        // The mean level corrects for seasonal changes in tide level.
        let z = self.reference.mean_sum(t)?;
        let s = self.reference.sum(t)? - z;

        // The highest high and lowest low of a 30 hour window, kept while
        // they are near enough, and redone when stale (or at once if very
        // stale). A low is only looked for above mean level and a high
        // below, as in XTide.
        let diff = |x: Option<(i64, f64)>| x.map_or(i64::MAX, |(tx, _)| (tx - t).abs());
        let (difflow, diffhigh) = (diff(self.low), diff(self.high));
        if difflow > INTERVAL_S * STRETCH || (difflow > INTERVAL_S && s > 0.0) {
            self.low = Some(self.find_extreme(t, true)?);
        }
        if diffhigh > INTERVAL_S * STRETCH || (diffhigh > INTERVAL_S && s < 0.0) {
            self.high = Some(self.find_extreme(t, false)?);
        }
        let (lowlvl, highlvl) = match (self.low, self.high) {
            (Some(l), Some(h)) => (l.1, h.1),
            _ => (z, z),
        };

        // Improve the guess. A level that never leaves the mean (flat
        // curve) gets no correction.
        let span = if s > 0.0 { highlvl - z } else { lowlvl - z }.abs();
        let magicnum = if span > 1e-12 { 0.5 * s / span } else { 0.0 };
        t -= (magicnum * (self.high_time_s - self.low_time_s) as f64) as i64;
        let hi = self.atide(t)?;

        // Denormalise and apply the height offsets, blending the two
        // multipliers and the two adds with `magicnum` so there is no jump
        // when they differ.
        let (rh, rl, hh, hl) = (self.high_mul, self.low_mul, self.high_add, self.low_add);
        Ok(hi * ((rh + rl) / 2.0 + (rh - rl) * magicnum) + (hh + hl) / 2.0 + (hh - hl) * magicnum)
    }

    fn metric(&self, level: f64) -> f64 {
        match self.units {
            Units::Feet => level * M_PER_FT,
            _ => level,
        }
    }
}

impl Curve for SubordinatePredictor {
    fn kind(&self) -> StationKind {
        self.kind
    }

    fn value(&mut self, t_s: i64) -> Result<f64, TideError> {
        let level = self.level(t_s)?;
        Ok(self.metric(level))
    }

    fn slope(&mut self, t_s: i64) -> Result<f64, TideError> {
        let a = self.value(t_s - SLOPE_HALF_S)?;
        let b = self.value(t_s + SLOPE_HALF_S)?;
        Ok((b - a) / (2 * SLOPE_HALF_S) as f64)
    }

    fn events(&mut self, from_s: i64, to_s: i64) -> Result<Vec<Event>, TideError> {
        let mut out = Vec::new();
        if to_s <= from_s {
            return Ok(out);
        }
        let margin = self.high_time_s.abs().max(self.low_time_s.abs()) + 3600;
        let reference = find_events(&mut self.reference, from_s - margin, to_s + margin)?;
        for e in reference {
            let (dt, mul, add) = match e.kind {
                EventKind::High | EventKind::MaxFlood => {
                    (self.high_time_s, self.high_mul, self.high_add)
                }
                EventKind::Low | EventKind::MaxEbb => (self.low_time_s, self.low_mul, self.low_add),
                EventKind::Slack => continue,
            };
            let level = self.atide(e.t_s)? * mul + add;
            out.push(Event {
                t_s: e.t_s + dt,
                kind: e.kind,
                value: self.metric(level),
            });
        }
        if self.kind == StationKind::Current {
            out.extend(
                crate::events::scan_events(self, from_s, to_s)?
                    .into_iter()
                    .filter(|e| e.kind == EventKind::Slack),
            );
        }
        out.retain(|e| e.t_s >= from_s && e.t_s < to_s);
        out.sort_by_key(|e| e.t_s);
        Ok(out)
    }
}

/// The curve of station `record` of `stations`. A reference station gives
/// its own predictor; a subordinate gives its reference's predictor with the
/// offsets. A subordinate whose reference is missing, out of range, itself or
/// another subordinate (hidden references are fine) is
/// `TideError::MissingReference`, as is a record number not in the list.
/// `constants` gives the harmonic constants of a reference record; the caller
/// can cache them.
pub fn build_curve(
    tables: &Arc<Tables>,
    stations: &[StationRecord],
    record: usize,
    constants: &dyn Fn(usize) -> Result<Arc<Constants>, TideError>,
) -> Result<Box<dyn Curve + Send>, TideError> {
    let missing = |station: &str| TideError::MissingReference {
        station: station.to_string(),
    };
    let rec = stations
        .get(record)
        .ok_or_else(|| missing(&format!("record {record}")))?;
    match &rec.detail {
        StationDetail::Reference { .. } => {
            let p = ReferencePredictor::new(Arc::clone(tables), rec, constants(record)?)?;
            Ok(Box::new(p))
        }
        StationDetail::Subordinate(offsets) => {
            let r = offsets.reference;
            let reference = stations
                .get(r)
                .filter(|s| r != record && matches!(s.detail, StationDetail::Reference { .. }))
                .ok_or_else(|| missing(&rec.name))?;
            if reference.units != rec.units {
                return Err(TideError::InvalidInput(format!(
                    "{} and its reference {} have different units",
                    rec.name, reference.name
                )));
            }
            let p = ReferencePredictor::new(Arc::clone(tables), reference, constants(r)?)?;
            Ok(Box::new(SubordinatePredictor::new(
                p,
                reference,
                offsets.clone(),
                rec.units,
            )))
        }
    }
}
