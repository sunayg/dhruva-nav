// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Checks on the numbers, positions, boxes and times inside a panel widget.
//!
//! The host runs these on a plugin's panel before anything is sent, and the
//! engine runs the first one again as a second wall. Bad data from a plugin
//! is that plugin's mistake: it is refused with `invalid-input`, and neither
//! side stops the shared host for it.

use crate::msg::{Axis, Cell, GeoBox, LatLon, Quantity, UiKind};

/// Earliest time a panel may show: 1970-01-01T00:00:00Z, in ms.
pub const MIN_PANEL_TIME_MS: i64 = 0;
/// Latest time a panel may show: 9999-12-31T23:59:59.999Z, in ms (the same
/// range the engine keeps for track times).
pub const MAX_PANEL_TIME_MS: i64 = 253_402_300_799_999;

fn finite(x: f64, what: &str) -> Result<(), String> {
    if x.is_finite() {
        Ok(())
    } else {
        Err(format!("{what} is not a finite number"))
    }
}

/// A position: finite and on the globe.
pub fn check_position(p: &LatLon, what: &str) -> Result<(), String> {
    finite(p.lat_deg, what)?;
    finite(p.lon_deg, what)?;
    if p.lat_deg.abs() > 90.0 || p.lon_deg.abs() > 180.0 {
        return Err(format!("{what} is off the globe"));
    }
    Ok(())
}

/// Four box sides: finite and on the globe. South above north is not
/// looked at, and west above east is fine (it crosses 180 degrees).
pub fn check_corners(
    south_deg: f64,
    west_deg: f64,
    north_deg: f64,
    east_deg: f64,
    what: &str,
) -> Result<(), String> {
    for (v, w) in [
        (south_deg, "south"),
        (north_deg, "north"),
        (west_deg, "west"),
        (east_deg, "east"),
    ] {
        finite(v, &format!("{what} {w}"))?;
    }
    if south_deg.abs() > 90.0 || north_deg.abs() > 90.0 {
        return Err(format!("{what} is off the globe"));
    }
    if west_deg.abs() > 180.0 || east_deg.abs() > 180.0 {
        return Err(format!("{what} is off the globe"));
    }
    Ok(())
}

/// A box the person draws: finite, on the globe, south not above north.
/// West above east is fine: the box crosses 180 degrees.
pub fn check_box(b: &GeoBox, what: &str) -> Result<(), String> {
    check_corners(b.south_deg, b.west_deg, b.north_deg, b.east_deg, what)?;
    if b.south_deg > b.north_deg {
        return Err(format!("{what} has south above north"));
    }
    Ok(())
}

fn series_numbers(series: &[crate::msg::Series]) -> Result<(), String> {
    for s in series {
        for (x, y) in &s.points {
            finite(*x, "chart x")?;
            finite(*y, "chart y")?;
        }
    }
    Ok(())
}

/// A float overshoot this small in a progress fraction is rounding, not a
/// mistake: it is clamped to 0 or 1. More is refused.
pub const PROGRESS_SLACK: f32 = 1e-6;

/// A progress fraction, clamped if it overshoots 0..1 by at most
/// [`PROGRESS_SLACK`]; an error if not finite or further out.
pub fn check_progress(f: f32) -> Result<f32, String> {
    if !f.is_finite() {
        return Err("progress is not a finite number".into());
    }
    if (0.0..=1.0).contains(&f) {
        Ok(f)
    } else if f > 1.0 && f <= 1.0 + PROGRESS_SLACK {
        Ok(1.0)
    } else if (-PROGRESS_SLACK..0.0).contains(&f) {
        Ok(0.0)
    } else {
        Err("progress is outside 0 to 1".into())
    }
}

/// Finite numbers, positions on the globe and valid boxes in one widget.
/// The first problem, as text for a log line and the plugin's error.
pub fn kind_numbers(k: &UiKind) -> Result<(), String> {
    match k {
        UiKind::Value { number, .. } => finite(*number, "value"),
        UiKind::Number {
            value,
            min,
            max,
            step,
            ..
        } => {
            for (v, w) in [(value, "value"), (min, "min"), (max, "max"), (step, "step")] {
                finite(*v, w)?;
            }
            Ok(())
        }
        UiKind::Chart { series, .. } | UiKind::DataChart { series, .. } => series_numbers(series),
        UiKind::DataTable { rows, .. } => {
            for c in rows.iter().flatten() {
                match c {
                    Cell::Number(n, _) => finite(*n, "table number")?,
                    Cell::Position(p) => check_position(p, "table position")?,
                    Cell::Time(_) | Cell::Text(_) => {}
                }
            }
            Ok(())
        }
        UiKind::Area { at: Some(b), .. } => check_box(b, "area"),
        UiKind::Progress {
            fraction: Some(f), ..
        } => {
            if !f.is_finite() {
                return Err("progress is not a finite number".into());
            }
            if !(0.0..=1.0).contains(f) {
                return Err("progress is outside 0 to 1".into());
            }
            Ok(())
        }
        UiKind::Position { at: Some(p), .. } => check_position(p, "position"),
        _ => Ok(()),
    }
}

fn time_ms(ms: i64, what: &str) -> Result<(), String> {
    if (MIN_PANEL_TIME_MS..=MAX_PANEL_TIME_MS).contains(&ms) {
        Ok(())
    } else {
        Err(format!("{what} is outside 1970 to 9999"))
    }
}

/// A number that stands for a time (ms since 1970). Finite is checked
/// elsewhere; a non-finite value is refused here too.
fn time_f64(x: f64, what: &str) -> Result<(), String> {
    finite(x, what)?;
    // 2^53 is far above the range, so the comparison is exact enough.
    if x < MIN_PANEL_TIME_MS as f64 || x > MAX_PANEL_TIME_MS as f64 {
        return Err(format!("{what} is outside 1970 to 9999"));
    }
    Ok(())
}

/// Times inside one widget: a `time-utc` value, a time cell, a date-time,
/// and the x axis of a time chart (every value must be in 1970 to 9999).
pub fn kind_times(k: &UiKind) -> Result<(), String> {
    match k {
        UiKind::Value {
            number,
            quantity: Quantity::TimeUtc,
            ..
        } => time_f64(*number, "time value"),
        UiKind::Number {
            value,
            quantity: Quantity::TimeUtc,
            ..
        } => time_f64(*value, "time value"),
        UiKind::DateTime { utc_ms, .. } => time_ms(*utc_ms, "date and time"),
        UiKind::Chart {
            x: Axis::Time,
            series,
            ..
        } => {
            for s in series {
                for (x, _) in &s.points {
                    time_f64(*x, "chart time")?;
                }
            }
            Ok(())
        }
        UiKind::DataChart { x, y, series, .. } => {
            for s in series {
                for (px, py) in &s.points {
                    if matches!(x, Axis::Time) {
                        time_f64(*px, "chart time")?;
                    }
                    if matches!(y, Quantity::TimeUtc) {
                        time_f64(*py, "chart time")?;
                    }
                }
            }
            Ok(())
        }
        UiKind::DataTable { rows, .. } => {
            for c in rows.iter().flatten() {
                match c {
                    Cell::Time(ms) => time_ms(*ms, "table time")?,
                    Cell::Number(n, Quantity::TimeUtc) => time_f64(*n, "table time")?,
                    _ => {}
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(number: f64, quantity: Quantity) -> UiKind {
        UiKind::Value {
            label: "v".into(),
            number,
            quantity,
        }
    }

    #[test]
    fn times_have_edges_and_only_time_quantities_are_ranged() {
        let t = |n| value(n, Quantity::TimeUtc);
        assert!(kind_times(&t(0.0)).is_ok());
        assert!(kind_times(&t(MAX_PANEL_TIME_MS as f64)).is_ok());
        assert!(kind_times(&t(-1.0)).is_err());
        assert!(kind_times(&t(1e18)).is_err());
        assert!(kind_times(&t(f64::NAN)).is_err());
        assert!(kind_times(&value(1e18, Quantity::Count)).is_ok());
        assert!(
            kind_times(&UiKind::DateTime {
                label: "d".into(),
                utc_ms: i64::MAX
            })
            .is_err()
        );
    }

    #[test]
    fn a_box_may_cross_180_but_not_the_globe_or_the_poles() {
        let b = |s, w, n, e| GeoBox {
            south_deg: s,
            west_deg: w,
            north_deg: n,
            east_deg: e,
        };
        assert!(check_box(&b(-1.0, 179.0, 1.0, -179.0), "b").is_ok());
        assert!(check_box(&b(2.0, 0.0, 1.0, 1.0), "b").is_err());
        assert!(check_box(&b(0.0, 0.0, 90.5, 1.0), "b").is_err());
        assert!(check_box(&b(0.0, 0.0, 1.0, 180.5), "b").is_err());
        assert!(check_box(&b(0.0, f64::NAN, 1.0, 1.0), "b").is_err());
    }
}
