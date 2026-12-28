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

/// One run (dataset) of a model's quantity, its parts joined.
struct Run {
    /// Any part: a sample reads the other with it.
    id: String,
    run_time_ms: i64,
    /// The order the runs came in, for two of one run time.
    generation: u64,
    valid_times_ms: Vec<i64>,
    areas: Vec<Bbox>,
    readable: bool,
}

impl Run {
    fn covers(&self, at: LatLon, time_ms: i64) -> bool {
        let in_time = matches!(
            (self.valid_times_ms.first(), self.valid_times_ms.last()),
            (Some(a), Some(b)) if (*a..=*b).contains(&time_ms)
        );
        // A point at 180 is also at -180.
        in_time
            && self.areas.iter().any(|a| {
                (a.south_deg..=a.north_deg).contains(&at.lat)
                    && ((a.west_deg..=a.east_deg).contains(&at.lon)
                        || (at.lon == 180.0 && a.west_deg == -180.0))
            })
    }
}

/// The runs of one (publisher, source, quantity, level).
struct Model {
    publisher: String,
    source: String,
    quantity: FieldQuantity,
    level: FieldLevel,
    /// By dataset.
    runs: BTreeMap<String, Run>,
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
        let run = model.runs.entry(m.dataset).or_insert_with(|| Run {
            id: info.id,
            run_time_ms: m.run_time_ms,
            generation: 0,
            valid_times_ms: m.valid_times_ms,
            areas: Vec::new(),
            readable: true,
        });
        run.areas.push(info.area);
        run.generation = run.generation.max(generation);
        run.readable &= readable;
    }
    by.into_values().collect()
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
    /// passed.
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
        let mut by_time: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        for (i, (_, time_ms)) in asks.iter().enumerate() {
            by_time.entry(*time_ms).or_default().push(i);
        }
        let mut out = Forecasts::default();
        // Field ids of the runs that could not be read.
        let mut unreadable: BTreeSet<String> = BTreeSet::new();
        for model in models(&fields) {
            let mut runs: Vec<&Run> = model.runs.values().collect();
            runs.sort_by_key(|r| std::cmp::Reverse((r.run_time_ms, r.generation)));
            for (&time_ms, indices) in &by_time {
                let mut wanted = indices.clone();
                for run in &runs {
                    let (here, mut rest): (Vec<usize>, Vec<usize>) = wanted
                        .into_iter()
                        .partition(|&i| run.covers(asks[i].0, time_ms));
                    if here.is_empty() {
                        wanted = rest;
                        continue;
                    }
                    if !run.readable || unreadable.contains(&run.id) {
                        unreadable.insert(run.id.clone());
                        rest.extend(here);
                        wanted = rest;
                        continue;
                    }
                    in_time()?;
                    let points: Vec<(f64, f64)> = here
                        .iter()
                        .map(|&i| (asks[i].0.lat, asks[i].0.lon))
                        .collect();
                    match fields.sample(std::slice::from_ref(&run.id), &points, time_ms) {
                        Ok(sampled) => {
                            let all = sampled.into_iter().next().unwrap_or_default();
                            let each = model.quantity.components();
                            for (&ask, values) in here.iter().zip(all.chunks(each)) {
                                if is_data(model.quantity, values) {
                                    out.values.push(ForecastValue {
                                        ask,
                                        quantity: model.quantity,
                                        level: model.level,
                                        publisher: model.publisher.clone(),
                                        source: model.source.clone(),
                                        run_time_ms: run.run_time_ms,
                                        values: values.to_vec(),
                                    });
                                } else {
                                    rest.push(ask);
                                }
                            }
                        }
                        Err(e) => {
                            // Gone since the list was made: nothing to count.
                            if matches!(e, HostError::Failed(_)) {
                                eprintln!("dhruva: weather: field {:?} skipped: {e:?}", run.id);
                                unreadable.insert(run.id.clone());
                            }
                            rest.extend(here);
                        }
                    }
                    wanted = rest;
                }
            }
        }
        out.unreadable = unreadable.len();
        Ok(out)
    }
}
