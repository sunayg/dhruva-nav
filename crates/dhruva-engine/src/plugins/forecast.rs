// SPDX-License-Identifier: GPL-3.0-or-later

//! Downloaded weather at points ([`Engine::downloaded_weather`]): every
//! field in the store, whether or not its layer is switched on. Only the
//! field store's own short lock is taken, never `core`; nothing here is on
//! an alarm path.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use dhruva_core::LatLon;
use dhruva_plugin_protocol::{Bbox, FieldLevel, FieldQuantity, HostError, check_field_point};

use super::field_render::ramps;
use super::fields::FieldStore;
use crate::engine::Engine;

/// The most places and times one call takes.
pub const MAX_FORECAST_ASKS: usize = 100;

/// What one model's field has for one ask.
#[derive(Debug, Clone, PartialEq)]
pub struct ForecastValue {
    /// Index into the asks.
    pub ask: usize,
    pub quantity: FieldQuantity,
    pub level: FieldLevel,
    pub publisher: String,
    pub source: String,
    /// The run the values are from.
    pub run_time_ms: i64,
    /// One value, or two (u, v) for a vector quantity, in the field's units.
    pub values: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Forecasts {
    pub values: Vec<ForecastValue>,
    /// Runs that were wanted and could not be read.
    pub unreadable: usize,
}

/// One field: a whole run, or one half of a run split at the antimeridian.
/// Each half has its own run and times.
struct Part {
    id: String,
    part: u8,
    run_time_ms: i64,
    /// The order the fields came in, for two of one run time.
    generation: u64,
    valid_times_ms: Vec<i64>,
    area: Bbox,
    readable: bool,
}

impl Part {
    fn has_time(&self, time_ms: i64) -> bool {
        matches!(
            (self.valid_times_ms.first(), self.valid_times_ms.last()),
            (Some(a), Some(b)) if (*a..=*b).contains(&time_ms)
        )
    }
}

/// The part of a run that a sample at `at` reads, by the field store's own
/// rule: the first that holds the point, and a point at 180 is also at -180.
fn part_at(parts: &[Part], at: LatLon) -> Option<usize> {
    let holding = |lon: f64| {
        parts.iter().position(|p| {
            (p.area.south_deg..=p.area.north_deg).contains(&at.lat)
                && (p.area.west_deg..=p.area.east_deg).contains(&lon)
        })
    };
    holding(at.lon).or_else(|| (at.lon == 180.0).then(|| holding(-180.0))?)
}

/// The runs of one (publisher, source, quantity, level).
struct Model {
    publisher: String,
    source: String,
    quantity: FieldQuantity,
    level: FieldLevel,
    /// The parts of each dataset, by part number.
    runs: BTreeMap<String, Vec<Part>>,
}

fn models(fields: &FieldStore) -> Vec<Model> {
    let mut by: BTreeMap<(String, String, String), Model> = BTreeMap::new();
    for (info, generation, readable) in fields.list_for_layers() {
        let m = info.meta;
        let key = (
            info.publisher.clone(),
            m.source.clone(),
            format!("{:?}|{:?}", m.quantity, m.level),
        );
        let model = by.entry(key).or_insert_with(|| Model {
            publisher: info.publisher,
            source: m.source,
            quantity: m.quantity,
            level: m.level,
            runs: BTreeMap::new(),
        });
        let parts = model.runs.entry(m.dataset).or_default();
        parts.push(Part {
            id: info.id,
            part: m.part,
            run_time_ms: m.run_time_ms,
            generation,
            valid_times_ms: m.valid_times_ms,
            area: info.area,
            readable,
        });
        parts.sort_by_key(|p| p.part);
    }
    by.into_values().collect()
}

/// Are these still the fields a sample of them reads, none replaced?
fn unchanged(fields: &FieldStore, parts: &[Part]) -> bool {
    let mut listed: Vec<(String, u64)> =
        parts.iter().map(|p| (p.id.clone(), p.generation)).collect();
    listed.sort();
    fields.pair_generations(&parts[0].id) == listed
}

/// Is this data? The same rule as what the chart shows.
fn is_data(q: FieldQuantity, values: &[f32]) -> bool {
    let size = match values {
        [x] => *x,
        [u, v] => f64::from(*u).hypot(f64::from(*v)) as f32,
        _ => return false,
    };
    values.iter().all(|x| x.is_finite()) && ramps::is_sane(q, ramps::to_display(q, size))
}

impl Engine {
    /// The downloaded weather at each (place, time): for every model and
    /// quantity, from the newest run that has a value there. Asks with no
    /// value get none. `Unavailable` without a plugin system, `TooLarge`
    /// for more than [`MAX_FORECAST_ASKS`] asks, `Busy` once `until` has
    /// passed or if the fields are replaced while each of two reads runs.
    /// Reading changes nothing about what the store keeps in memory.
    pub fn downloaded_weather(
        &self,
        asks: &[(LatLon, i64)],
        until: Instant,
    ) -> std::result::Result<Forecasts, HostError> {
        let Some(fields) = self.plugin_fields() else {
            return Err(HostError::Unavailable("plugins are off".into()));
        };
        if asks.len() > MAX_FORECAST_ASKS {
            return Err(HostError::TooLarge);
        }
        for (at, _) in asks {
            check_field_point(at.lat, at.lon)?;
        }
        let in_time = || {
            if Instant::now() < until {
                Ok(())
            } else {
                Err(HostError::Busy)
            }
        };
        in_time()?;
        // A field replaced while it was read could give new values the old
        // run time: then everything is read once more.
        for _ in 0..2 {
            if let Some(out) = read(&fields, asks, &in_time)? {
                return Ok(out);
            }
        }
        Err(HostError::Busy)
    }
}

/// One go at [`Engine::downloaded_weather`]. `None`: a field changed while
/// it was read.
fn read(
    fields: &FieldStore,
    asks: &[(LatLon, i64)],
    in_time: &dyn Fn() -> Result<(), HostError>,
) -> Result<Option<Forecasts>, HostError> {
    let mut by_time: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (i, (_, time_ms)) in asks.iter().enumerate() {
        by_time.entry(*time_ms).or_default().push(i);
    }
    let mut out = Forecasts::default();
    // The runs that could not be read, each by its first part's id.
    let mut unreadable: BTreeSet<String> = BTreeSet::new();
    for model in models(fields) {
        // Every part of every run, newest first.
        let mut newest: Vec<(&[Part], usize)> = model
            .runs
            .values()
            .flat_map(|parts| (0..parts.len()).map(move |k| (parts.as_slice(), k)))
            .collect();
        newest.sort_by_key(|&(parts, k)| {
            std::cmp::Reverse((parts[k].run_time_ms, parts[k].generation))
        });
        for (&time_ms, indices) in &by_time {
            let mut wanted = indices.clone();
            for &(parts, k) in &newest {
                let part = &parts[k];
                let (here, mut rest): (Vec<usize>, Vec<usize>) = wanted
                    .into_iter()
                    .partition(|&i| part.has_time(time_ms) && part_at(parts, asks[i].0) == Some(k));
                if here.is_empty() {
                    wanted = rest;
                    continue;
                }
                let run = &parts[0].id;
                if parts.iter().any(|p| !p.readable) || unreadable.contains(run) {
                    unreadable.insert(run.clone());
                    rest.extend(here);
                    wanted = rest;
                    continue;
                }
                in_time()?;
                let points: Vec<(f64, f64)> = here
                    .iter()
                    .map(|&i| (asks[i].0.lat, asks[i].0.lon))
                    .collect();
                let sampled = fields.sample_quiet(&part.id, &points, time_ms);
                if !unchanged(fields, parts) {
                    return Ok(None);
                }
                match sampled {
                    Ok(all) => {
                        let each = model.quantity.components();
                        for (&ask, values) in here.iter().zip(all.chunks(each)) {
                            if is_data(model.quantity, values) {
                                out.values.push(ForecastValue {
                                    ask,
                                    quantity: model.quantity,
                                    level: model.level,
                                    publisher: model.publisher.clone(),
                                    source: model.source.clone(),
                                    run_time_ms: part.run_time_ms,
                                    values: values.to_vec(),
                                });
                            } else {
                                rest.push(ask);
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("dhruva: weather: field {:?} skipped: {e:?}", part.id);
                        unreadable.insert(run.clone());
                        rest.extend(here);
                    }
                }
                wanted = rest;
            }
        }
    }
    out.unreadable = unreadable.len();
    Ok(Some(out))
}
