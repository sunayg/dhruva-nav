// SPDX-License-Identifier: GPL-3.0-or-later
//! Loading of the NOAA fixtures in `tests/fixtures/noaa`.
#![allow(dead_code)]

use std::path::Path;

fn load(file: &str) -> serde_json::Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/noaa")
        .join(file);
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn unix_s(y: i64, mo: i64, d: i64, h: i64, mi: i64) -> i64 {
    days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60
}

/// "YYYY-MM-DD HH:MM" as unix seconds (UTC).
pub fn parse_time(s: &str) -> i64 {
    let n: Vec<i64> = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .map(|p| p.parse().expect("number"))
        .collect();
    assert_eq!(n.len(), 5, "time {s}");
    unix_s(n[0], n[1], n[2], n[3], n[4])
}

fn num(v: &serde_json::Value) -> f64 {
    match v {
        serde_json::Value::String(s) => s.parse().expect("number string"),
        other => other.as_f64().expect("number"),
    }
}

/// Hourly heights, metres above MLLW.
pub fn noaa_series(file: &str) -> Vec<(i64, f64)> {
    let j = load(file);
    j["predictions"]
        .as_array()
        .expect("predictions")
        .iter()
        .map(|p| (parse_time(p["t"].as_str().expect("t")), num(&p["v"])))
        .collect()
}

/// High and low waters.
pub fn noaa_hilo(file: &str) -> Vec<(i64, char, f64)> {
    let j = load(file);
    j["predictions"]
        .as_array()
        .expect("predictions")
        .iter()
        .map(|p| {
            (
                parse_time(p["t"].as_str().expect("t")),
                p["type"]
                    .as_str()
                    .expect("type")
                    .chars()
                    .next()
                    .expect("H|L"),
                num(&p["v"]),
            )
        })
        .collect()
}

/// Current events: (time, "flood" | "ebb" | "slack", knots).
pub fn noaa_currents(file: &str) -> Vec<(i64, String, f64)> {
    let j = load(file);
    j["current_predictions"]["cp"]
        .as_array()
        .expect("cp")
        .iter()
        .map(|p| {
            (
                parse_time(p["Time"].as_str().expect("Time")),
                p["Type"].as_str().expect("Type").to_string(),
                num(&p["Velocity_Major"]),
            )
        })
        .collect()
}
