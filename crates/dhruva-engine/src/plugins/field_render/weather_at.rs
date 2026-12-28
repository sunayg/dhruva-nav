// SPDX-License-Identifier: GPL-3.0-or-later
//! Tap to read (weather plan, Task B4): what the shown fields say at a
//! point, at the chart time. The engine samples the field store; no plugin
//! is called.

use dhruva_plugin_protocol::{FieldMeta, FieldQuantity};

use super::{layer_id, ramps};
use crate::engine::Engine;

/// One value, or the two parts of a vector, in SI units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WeatherNumber {
    /// Pressure in Pa, heights in m, periods in s, directions in degrees
    /// true (where it comes from), rain in kg m⁻² s⁻¹, gust in m/s.
    Scalar(f32),
    /// Wind or current in m/s: `u` towards east, `v` towards north.
    Vector { u: f32, v: f32 },
}

/// What one shown field says at the point.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherValue {
    pub quantity: FieldQuantity,
    pub value: WeatherNumber,
    /// The source text the plugin gave ("GFS 0.25° · NOAA").
    pub source: String,
    pub run_ms: i64,
    /// The chart time that was sampled, UTC milliseconds.
    pub valid_ms: i64,
    /// Hours from the run to `valid_ms`, to one decimal place.
    pub step_offset_h: f32,
}

/// The place of a quantity in the answer: the sailing set, in order.
fn rank(q: FieldQuantity) -> u8 {
    use FieldQuantity as Q;
    match q {
        Q::WindMps => 0,
        Q::GustMps => 1,
        Q::PressureMslPa => 2,
        Q::WaveHeightM => 3,
        Q::WaveDirMeanFromDeg | Q::WaveDirPeakFromDeg => 4,
        Q::WavePeriodMeanS | Q::WavePeriodPeakS => 5,
        Q::RainRateKgM2S => 6,
        Q::CurrentMps => 7,
        _ => 8,
    }
}

impl Engine {
    /// The values of the field layers that are on, at a point and the
    /// chart time, in the sailing-set order (wind, gust, pressure, wave
    /// height, direction, period, rain, current); two publishers of one
    /// quantity give two entries, in the order of their layer ids. A field
    /// with no data there, or a value that is not sane (NaN, a wild number
    /// from a bad file), is left out. Empty outside every dataset. SI
    /// units; the app converts them.
    ///
    /// The store is read under its own short lock, never under `core`.
    pub fn weather_at(&self, lat_deg: f64, lon_deg: f64) -> Vec<WeatherValue> {
        let at = self.field_time_ms();
        // Longitudes come from a map that can wrap: 190° is -170°.
        let lon_deg = if lon_deg.is_finite() && !(-180.0..=180.0).contains(&lon_deg) {
            (lon_deg + 180.0).rem_euclid(360.0) - 180.0
        } else {
            lon_deg
        };
        // Each layer that is on, with the run (dataset) shown at the point.
        let on: std::collections::HashMap<String, String> = self
            .field_entries()
            .into_iter()
            .filter(|e| e.on)
            .filter_map(|e| {
                let run = e
                    .layer
                    .shown(at)
                    .into_iter()
                    .find(|g| g.has_point(lat_deg, lon_deg))?;
                Some((e.layer.id.clone(), run.dataset.clone()))
            })
            .collect();
        let Some(m) = self.plugin_manager().filter(|_| !on.is_empty()) else {
            return Vec::new();
        };
        let shown = |publisher: &str, meta: &FieldMeta| {
            let id = layer_id(publisher, &meta.source, meta.quantity, meta.level);
            on.get(&id) == Some(&meta.dataset)
        };
        let Ok(points) = m.fields().values_of(&shown, lat_deg, lon_deg, at) else {
            return Vec::new();
        };
        let mut out: Vec<(u8, String, WeatherValue)> = points
            .into_iter()
            .filter_map(|p| {
                let id = layer_id(&p.publisher, &p.source, p.quantity, p.level);
                let q = p.quantity;
                let value = match p.values.as_slice() {
                    [x] if ramps::is_sane(q, ramps::to_display(q, *x)) => WeatherNumber::Scalar(*x),
                    [u, v]
                        if u.is_finite()
                            && v.is_finite()
                            && ramps::is_sane(
                                q,
                                ramps::to_display(q, (*u as f64).hypot(*v as f64) as f32),
                            ) =>
                    {
                        WeatherNumber::Vector { u: *u, v: *v }
                    }
                    _ => return None,
                };
                let hours = at.saturating_sub(p.run_time_ms) as f64 / 3_600_000.0;
                Some((
                    rank(q),
                    id,
                    WeatherValue {
                        quantity: q,
                        value,
                        source: p.source,
                        run_ms: p.run_time_ms,
                        valid_ms: at,
                        step_offset_h: ((hours * 10.0).round() / 10.0) as f32,
                    },
                ))
            })
            .collect();
        out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        out.into_iter().map(|(_, _, v)| v).collect()
    }
}
