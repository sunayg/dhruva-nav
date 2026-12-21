// SPDX-License-Identifier: GPL-3.0-or-later
//! High and low water, slack water and maximum flood and ebb of a curve.
//!
//! The curve is scanned in 10 minute steps for sign changes of its slope
//! (extrema) and, for currents, of its value (slack); each is then refined by
//! bisection to one second. Slack looks at the value, not the slope: the
//! slope of a knots² current is unbounded near zero.

use crate::error::TideError;
use crate::predict::Curve;
use crate::station::StationKind;

/// Scan step, seconds. Shorter than any real half cycle by a wide margin.
const STEP_S: i64 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    High,
    Low,
    Slack,
    MaxFlood,
    MaxEbb,
}

/// One event: unix time, kind, and the curve's value then (metres or knots).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Event {
    pub t_s: i64,
    pub kind: EventKind,
    pub value: f64,
}

/// Events of `curve` inside `[from_s, to_s)`, sorted by time. A local maximum
/// while ebbing (or minimum while flooding) is not reported (ruling 11). Any
/// error of the curve, such as a year outside the tables, is returned.
pub fn find_events(curve: &mut dyn Curve, from_s: i64, to_s: i64) -> Result<Vec<Event>, TideError> {
    scan_events(curve, from_s, to_s)
}

/// `find_events` for any curve, also one that is not a trait object (the
/// default of `Curve::events`).
pub(crate) fn scan_events<C: Curve + ?Sized>(
    curve: &mut C,
    from_s: i64,
    to_s: i64,
) -> Result<Vec<Event>, TideError> {
    let mut out = Vec::new();
    if to_s <= from_s {
        return Ok(out);
    }
    let current = curve.kind() == StationKind::Current;
    let mut t0 = from_s;
    let mut v0 = curve.value(t0)?;
    let mut s0 = curve.slope(t0)?;
    while t0 < to_s {
        let t1 = t0.saturating_add(STEP_S).min(to_s);
        let v1 = curve.value(t1)?;
        let s1 = curve.slope(t1)?;
        // A rising (positive) slope turning non-positive is a maximum.
        if (s0 > 0.0) != (s1 > 0.0) {
            let t = bisect(t0, t1, s0 > 0.0, |t| Ok(curve.slope(t)? > 0.0))?;
            let value = curve.value(t)?;
            let maximum = s0 > 0.0;
            let kind = match (current, maximum) {
                (false, true) => Some(EventKind::High),
                (false, false) => Some(EventKind::Low),
                (true, true) if value > 0.0 => Some(EventKind::MaxFlood),
                (true, false) if value < 0.0 => Some(EventKind::MaxEbb),
                _ => None,
            };
            if let Some(kind) = kind {
                out.push(Event {
                    t_s: t,
                    kind,
                    value,
                });
            }
        }
        if current && (v0 > 0.0) != (v1 > 0.0) {
            let t = bisect(t0, t1, v0 > 0.0, |t| Ok(curve.value(t)? > 0.0))?;
            let value = curve.value(t)?;
            out.push(Event {
                t_s: t,
                kind: EventKind::Slack,
                value,
            });
        }
        (t0, v0, s0) = (t1, v1, s1);
    }
    out.retain(|e| e.t_s >= from_s && e.t_s < to_s);
    out.sort_by_key(|e| e.t_s);
    Ok(out)
}

/// The time in `[lo, hi]` (to one second) where `positive` changes from
/// `lo_positive` to its opposite; returns the first second on the far side.
fn bisect(
    mut lo: i64,
    mut hi: i64,
    lo_positive: bool,
    mut positive: impl FnMut(i64) -> Result<bool, TideError>,
) -> Result<i64, TideError> {
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if positive(mid)? == lo_positive {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(hi)
}
