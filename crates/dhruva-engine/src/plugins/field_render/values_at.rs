// SPDX-License-Identifier: GPL-3.0-or-later
//! Tap to read (design §5.3): what the shown fields say at a
//! point, at the chart time. The engine samples the field store; no plugin
//! is called.

use dhruva_plugin_protocol::{FieldMeta, FieldQuantity, Permission};

use super::{has_point, layer_id, ramps};
use crate::engine::Engine;
use crate::plugins::fields::Coverage;
use dhruva_core::LatLon;

/// One value, or the two parts of a vector, in SI units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldNumber {
    /// Pressure in Pa, heights in m, periods in s, directions in degrees
    /// true (where it comes from), rain in kg m⁻² s⁻¹, gust in m/s.
    Scalar(f32),
    /// Wind or current in m/s: `u` towards east, `v` towards north.
    Vector { u: f32, v: f32 },
}

/// What one shown field says at the point.
#[derive(Debug, Clone, PartialEq)]
pub struct PointValue {
    /// The id of the plugin that publishes the field.
    pub plugin: String,
    pub quantity: FieldQuantity,
    pub value: FieldNumber,
    /// The source text the plugin gave ("GFS 0.25° · NOAA").
    pub source: String,
    pub run_ms: i64,
    /// The chart time that was sampled, UTC milliseconds.
    pub valid_ms: i64,
    /// Hours from the run to `valid_ms`, to one decimal place.
    pub step_offset_h: f32,
}

/// A plugin's shown data ends before the chart time, or starts after it.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldGap {
    pub plugin: String,
    pub plugin_name: String,
    /// Empty: nothing the plugin shows has data at this time.
    pub quantities: Vec<FieldQuantity>,
    /// The last time with data, or the first when `before`. UTC ms.
    pub edge_ms: i64,
    pub before: bool,
}

/// The gap in one plugin's shown fields at a place and time, if any: the
/// quantities with no data then, when, and whether that is before the data.
fn gap(
    all: &[&Coverage],
    lat: f64,
    lon: f64,
    at_ms: i64,
) -> Option<(Vec<FieldQuantity>, i64, bool)> {
    let mut here: Vec<&Coverage> = all
        .iter()
        .copied()
        .filter(|c| has_point(std::slice::from_ref(&c.area), lat, lon))
        .collect();
    if here.is_empty() {
        here = all.to_vec();
    }
    let has = |q| here.iter().any(|c| c.quantity == q && c.has_data(at_ms));
    let ended: Vec<&&Coverage> = here.iter().filter(|c| !has(c.quantity)).collect();
    let last = ended.iter().map(|c| c.last_ms).filter(|t| *t < at_ms).max();
    let first = ended
        .iter()
        .map(|c| c.first_ms)
        .filter(|t| *t > at_ms)
        .min();
    let (edge_ms, before) = match last {
        Some(t) => (t, false),
        None => (first?, true),
    };
    let mut quantities: Vec<FieldQuantity> = Vec::new();
    if here.iter().any(|c| has(c.quantity)) {
        for c in &ended {
            if !quantities.contains(&c.quantity) {
                quantities.push(c.quantity);
            }
        }
        quantities.sort_by_key(|q| rank(*q));
    }
    Some((quantities, edge_ms, before))
}

/// The sampled values of one field as a number, unless there is no data or
/// the value is not sane (NaN, a wild number from a bad file).
fn number(q: FieldQuantity, values: &[f32]) -> Option<FieldNumber> {
    match values {
        [x] if ramps::is_sane(q, ramps::to_display(q, *x)) => Some(FieldNumber::Scalar(*x)),
        [u, v]
            if u.is_finite()
                && v.is_finite()
                && ramps::is_sane(q, ramps::to_display(q, (*u as f64).hypot(*v as f64) as f32)) =>
        {
            Some(FieldNumber::Vector { u: *u, v: *v })
        }
        _ => None,
    }
}

/// A value for a cell that asks for "this field's value here".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldHere {
    pub quantity: FieldQuantity,
    pub value: FieldNumber,
    /// At the boat; if not, at mid-chart.
    pub at_boat: bool,
}

/// Longitudes come from a map that can wrap: 190° is -170°.
fn wrap_lon(lon: f64) -> f64 {
    if lon.is_finite() && !(-180.0..=180.0).contains(&lon) {
        (lon + 180.0).rem_euclid(360.0) - 180.0
    } else {
        lon
    }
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
    /// The shown fields that have run out (or not started) at `time_ms`, one
    /// entry a plugin, so an empty chart is never read as calm. Fields whose
    /// area holds the place count; with none there, all that are shown. A
    /// quantity is a gap only when none of its fields there has data.
    pub fn field_gaps(&self, lat_deg: f64, lon_deg: f64, time_ms: i64) -> Vec<FieldGap> {
        let Some(m) = self.plugin_manager() else {
            return Vec::new();
        };
        let all = m.fields().coverage();
        let mut by_plugin: std::collections::BTreeMap<&str, Vec<&Coverage>> = Default::default();
        for c in &all {
            by_plugin.entry(&c.publisher).or_default().push(c);
        }
        if by_plugin.is_empty() {
            return Vec::new();
        }
        let plugins = self.plugins();
        let lon_deg = wrap_lon(lon_deg);
        by_plugin
            .into_iter()
            .filter_map(|(id, fields)| {
                let (quantities, edge_ms, before) = gap(&fields, lat_deg, lon_deg, time_ms)?;
                Some(FieldGap {
                    plugin: id.to_string(),
                    plugin_name: plugins
                        .iter()
                        .find(|p| p.id == id)
                        .map_or_else(|| id.to_string(), |p| p.name.clone()),
                    quantities,
                    edge_ms,
                    before,
                })
            })
            .collect()
    }

    /// The values of the field layers that are on, at a point and the
    /// chart time, in the sailing-set order (wind, gust, pressure, wave
    /// height, direction, period, rain, current); two publishers of one
    /// quantity give two entries, in the order of their layer ids. A field
    /// with no data there, or a value that is not sane (NaN, a wild number
    /// from a bad file), is left out. Empty outside every dataset. SI
    /// units; the app converts them.
    ///
    /// The store is read under its own short lock, never under `core`.
    pub fn fields_at(&self, lat_deg: f64, lon_deg: f64) -> Vec<PointValue> {
        let at = self.field_time_ms();
        let lon_deg = wrap_lon(lon_deg);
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
        let mut out: Vec<(u8, String, PointValue)> = points
            .into_iter()
            .filter_map(|p| {
                let id = layer_id(&p.publisher, &p.source, p.quantity, p.level);
                let q = p.quantity;
                let value = number(q, &p.values)?;
                let hours = at.saturating_sub(p.run_time_ms) as f64 / 3_600_000.0;
                Some((
                    rank(q),
                    id,
                    PointValue {
                        plugin: p.publisher,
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

    /// The value, at the chart time, of the first of `fields` that has data
    /// at the boat, or else at mid-chart. For the cells of `plugin`, which
    /// may name its own fields, or with `fields-read` any.
    pub fn field_here(
        &self,
        plugin: &str,
        fields: &[String],
        boat: Option<LatLon>,
        mid: LatLon,
    ) -> Option<FieldHere> {
        let m = self.plugin_manager()?;
        let others = m
            .store()
            .is_some_and(|s| super::super::perms::allowed(s, plugin, Permission::FieldsRead));
        let at = self.field_time_ms();
        let store = m.fields();
        let readable: Vec<_> = fields
            .iter()
            .filter_map(|id| Some((id, store.info_of(id)?)))
            .filter(|(_, info)| info.publisher == plugin || others)
            .collect();
        let places = [(boat, true), (Some(mid), false)];
        for (place, at_boat) in places {
            let Some(place) = place else { continue };
            let point = [(place.lat, wrap_lon(place.lon))];
            for (id, info) in &readable {
                let Ok(values) = store.sample(std::slice::from_ref(*id), &point, at) else {
                    continue;
                };
                let quantity = info.meta.quantity;
                if let Some(value) = values.first().and_then(|v| number(quantity, v)) {
                    return Some(FieldHere {
                        quantity,
                        value,
                        at_boat,
                    });
                }
            }
        }
        None
    }
}
