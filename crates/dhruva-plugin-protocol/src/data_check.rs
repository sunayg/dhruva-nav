// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Checks on the numbers, positions, boxes and times inside a panel widget.
//!
//! The host runs these on a plugin's panel before anything is sent, and the
//! engine runs the first one again as a second wall. Bad data from a plugin
//! is that plugin's mistake: it is refused with `invalid-input`, and neither
//! side stops the shared host for it.

use crate::msg::{Axis, Cell, FetchRequest, GeoBox, LatLon, Offers, Quantity, UiKind, Value};
use crate::{MAX_ARGS, MAX_ID_BYTES, MAX_LABEL_CHARS};

/// Longest URL a plugin may ask for, in bytes.
pub const MAX_URL_BYTES: usize = 2048;
/// Longest request header name, in bytes.
pub const MAX_HEADER_NAME_BYTES: usize = 256;
/// Longest request header value, in bytes.
pub const MAX_HEADER_VALUE_BYTES: usize = 4096;
/// Longest file name in the plugin's data folder, in bytes.
pub const MAX_FILE_NAME_BYTES: usize = 255;
/// Longest file extension a picker asks for, in bytes.
pub const MAX_EXTENSION_BYTES: usize = 16;

/// An id a plugin chooses (layer, panel, node, command): not empty, at most
/// [`MAX_ID_BYTES`] bytes, no control character.
pub fn check_id(s: &str, what: &str) -> Result<(), String> {
    if s.is_empty() || s.len() > MAX_ID_BYTES {
        return Err(format!(
            "{what}: id is empty or longer than {MAX_ID_BYTES} bytes"
        ));
    }
    if s.chars().any(char::is_control) {
        return Err(format!("{what}: id has a control character"));
    }
    Ok(())
}

/// Longest text value in a command or job argument, in bytes.
pub const MAX_ARG_TEXT_BYTES: usize = 16 * 1024;

/// The arguments of a job a plugin starts with `jobs.start`, against what
/// its command declares. Commands declare no typed arguments yet, only
/// `takes-position`: so a command that takes a position gets exactly one
/// position argument and one that does not gets none. The rest is what any
/// argument must be: at most [`MAX_ARGS`], names that pass [`check_id`] and
/// differ from each other, finite numbers, positions on the globe and text
/// of at most [`MAX_ARG_TEXT_BYTES`].
pub fn check_job_args(args: &[(String, Value)], takes_position: bool) -> Result<(), String> {
    if args.len() > MAX_ARGS {
        return Err(format!("more than {MAX_ARGS} arguments"));
    }
    let mut positions = 0;
    for (i, (name, value)) in args.iter().enumerate() {
        check_id(name, "argument name")?;
        if args[..i].iter().any(|(n, _)| n == name) {
            return Err("two arguments have the same name".into());
        }
        match value {
            Value::Bool(_) | Value::Int(_) => {}
            Value::Float(f) => finite(*f, "argument")?,
            Value::Text(t) if t.len() > MAX_ARG_TEXT_BYTES => {
                return Err(format!(
                    "a text argument is longer than {MAX_ARG_TEXT_BYTES} bytes"
                ));
            }
            Value::Text(_) => {}
            Value::Position(at) => {
                check_position(at, "position argument")?;
                positions += 1;
            }
        }
    }
    match (takes_position, positions) {
        (true, 1) | (false, 0) => Ok(()),
        (true, _) => Err("the job takes exactly one position".into()),
        (false, _) => Err("the job takes no position".into()),
    }
}

/// The id of something to read (route, mark, track): at most
/// [`MAX_ID_BYTES`] bytes.
pub fn check_short_id(s: &str, what: &str) -> Result<(), String> {
    if s.len() > MAX_ID_BYTES {
        return Err(format!("{what} is longer than {MAX_ID_BYTES} bytes"));
    }
    Ok(())
}

/// A label, name or title: at most [`MAX_LABEL_CHARS`] chars.
pub fn check_label(s: &str, what: &str) -> Result<(), String> {
    if s.chars().take(MAX_LABEL_CHARS + 1).count() > MAX_LABEL_CHARS {
        return Err(format!("{what} is longer than {MAX_LABEL_CHARS} chars"));
    }
    Ok(())
}

/// The strings of a fetch: URL, header names and values, file name.
pub fn check_fetch(f: &FetchRequest) -> Result<(), String> {
    if f.url.len() > MAX_URL_BYTES {
        return Err("url is too long".into());
    }
    for (k, v) in &f.headers {
        if k.len() > MAX_HEADER_NAME_BYTES || v.len() > MAX_HEADER_VALUE_BYTES {
            return Err("header is too long".into());
        }
    }
    if f.to_file
        .as_ref()
        .is_some_and(|n| n.len() > MAX_FILE_NAME_BYTES)
    {
        return Err("file name is too long".into());
    }
    Ok(())
}

/// The strings of a file picker: title and extensions.
pub fn check_pick_file(title: &str, extensions: &[String]) -> Result<(), String> {
    check_label(title, "picker title")?;
    if extensions.iter().any(|e| e.len() > MAX_EXTENSION_BYTES) {
        return Err("extension is too long".into());
    }
    Ok(())
}

/// The ids and names a plugin offers in `Loaded`.
pub fn check_offer_strings(o: &Offers) -> Result<(), String> {
    for l in &o.layers {
        check_id(&l.id, "layer")?;
        check_label(&l.name, "layer name")?;
    }
    for p in &o.panels {
        check_id(&p.id, "panel")?;
        check_label(&p.title, "panel title")?;
    }
    for c in &o.commands {
        check_id(&c.name, "command")?;
        check_label(&c.title, "command title")?;
    }
    Ok(())
}

/// A progress bar widget's fraction, clamped like a job's (see
/// [`check_progress`]); the rest of the widget is left alone.
pub fn clamp_progress(k: &mut UiKind) -> Result<(), String> {
    if let UiKind::Progress {
        fraction: Some(f), ..
    } = k
    {
        *f = check_progress(*f)?;
    }
    Ok(())
}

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

/// Four box sides: finite, on the globe, south not above north. West above
/// east is fine (the box crosses 180 degrees).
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
    if south_deg > north_deg {
        return Err(format!("{what} has south above north"));
    }
    Ok(())
}

/// A box the person draws: finite, on the globe, south not above north.
/// West above east is fine: the box crosses 180 degrees.
pub fn check_box(b: &GeoBox, what: &str) -> Result<(), String> {
    check_corners(b.south_deg, b.west_deg, b.north_deg, b.east_deg, what)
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
                cell_values(c, "table")?;
            }
            Ok(())
        }
        UiKind::Rows { rows, .. } => {
            for c in rows.iter().flat_map(|r| r.detail.iter().chain(&r.value)) {
                cell_values(c, "row")?;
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

/// The numbers of one cell, in a table, a row or a chart button.
pub fn cell_values(c: &Cell, what: &str) -> Result<(), String> {
    match c {
        Cell::Number(n, _) => finite(*n, &format!("{what} number")),
        Cell::Position(p) => check_position(p, &format!("{what} position")),
        Cell::Time(_) | Cell::Text(_) | Cell::Age(_) | Cell::FieldHere(_) => Ok(()),
    }
}

/// The times of one cell.
pub fn cell_time(c: &Cell, what: &str) -> Result<(), String> {
    match c {
        Cell::Time(ms) => time_ms(*ms, what),
        Cell::Number(n, Quantity::TimeUtc) => time_f64(*n, what),
        Cell::Age(a) => time_ms(a.since_ms, what),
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

/// The time range of a feature of a time-based layer: both ends in 1970 to
/// 9999 and `to_ms` not before `from_ms`. The same rule in the host and the
/// engine. The engine leaves a feature that fails it out of the layer and
/// counts it, as it does a feature with a bad coordinate.
pub fn check_time_range(r: &crate::msg::TimeRange) -> Result<(), String> {
    time_ms(r.from_ms, "from-ms")?;
    time_ms(r.to_ms, "to-ms")?;
    if r.to_ms < r.from_ms {
        return Err("to-ms is before from-ms".into());
    }
    Ok(())
}

/// A time a plugin gives for a point of a route draft: UTC ms in 1970 to
/// 9999, as every time a plugin sends.
pub fn check_eta_ms(ms: i64, what: &str) -> Result<(), String> {
    time_ms(ms, what)
}

/// The values of a route draft with named points: each position on the
/// globe, each ETA in 1970 to 9999. The same rule in the host (which
/// refuses with `invalid-input` and sends nothing) and the engine (which
/// refuses that one message). Texts are not refused: the engine cleans and
/// cuts them.
pub fn check_named_route(r: &crate::msg::NamedRouteData) -> Result<(), String> {
    for (i, p) in r.points.iter().enumerate() {
        check_position(&p.at, &format!("route point {}", i + 1))?;
        if let Some(ms) = p.eta_ms {
            check_eta_ms(ms, &format!("route point {} time", i + 1))?;
        }
    }
    Ok(())
}

/// The ranges of a layer or a part: none (a plain layer) or one for each
/// of `features`. Anything else is one message the engine refuses.
pub fn check_layer_times(features: usize, times: usize) -> Result<(), String> {
    if times != 0 && times != features {
        return Err(format!(
            "a time-based layer needs one time range for each feature ({times} ranges, {features} features)"
        ));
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
                cell_time(c, "table time")?;
            }
            Ok(())
        }
        UiKind::Rows { rows, .. } => {
            for c in rows.iter().flat_map(|r| r.detail.iter().chain(&r.value)) {
                cell_time(c, "row time")?;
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
    fn a_time_range_is_in_1970_to_9999_and_not_backwards() {
        let r = |from_ms, to_ms| crate::msg::TimeRange { from_ms, to_ms };
        assert!(check_time_range(&r(0, 0)).is_ok());
        assert!(check_time_range(&r(1_000, 2_000)).is_ok());
        assert!(check_time_range(&r(0, MAX_PANEL_TIME_MS)).is_ok());
        assert!(check_time_range(&r(2_000, 1_000)).is_err());
        assert!(check_time_range(&r(-1, 5)).is_err());
        assert!(check_time_range(&r(5, MAX_PANEL_TIME_MS + 1)).is_err());
        assert!(check_time_range(&r(i64::MIN, i64::MAX)).is_err());
    }

    #[test]
    fn a_named_route_has_etas_in_range_and_positions_on_the_globe() {
        let pt = |lat, eta_ms| crate::msg::RoutePoint {
            at: LatLon {
                lat_deg: lat,
                lon_deg: 1.0,
            },
            name: None,
            note: None,
            eta_ms,
        };
        let route = |points| crate::msg::NamedRouteData {
            name: "r".into(),
            points,
        };
        assert!(check_named_route(&route(vec![pt(1.0, None), pt(2.0, Some(0))])).is_ok());
        assert!(
            check_named_route(&route(vec![
                pt(1.0, Some(MAX_PANEL_TIME_MS)),
                pt(2.0, None)
            ]))
            .is_ok()
        );
        let e = check_named_route(&route(vec![pt(1.0, None), pt(2.0, Some(-1))])).unwrap_err();
        assert!(e.contains("1970 to 9999"), "{e}");
        assert!(check_named_route(&route(vec![pt(1.0, Some(MAX_PANEL_TIME_MS + 1))])).is_err());
        assert!(check_named_route(&route(vec![pt(91.0, None)])).is_err());
        assert!(check_named_route(&route(vec![pt(f64::NAN, None)])).is_err());
    }

    #[test]
    fn layer_times_are_none_or_one_for_each_feature() {
        assert!(check_layer_times(5, 0).is_ok());
        assert!(check_layer_times(5, 5).is_ok());
        assert!(check_layer_times(0, 0).is_ok());
        assert!(check_layer_times(5, 4).is_err());
        assert!(check_layer_times(5, 6).is_err());
        assert!(check_layer_times(0, 1).is_err());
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
