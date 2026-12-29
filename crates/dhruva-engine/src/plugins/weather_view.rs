// SPDX-License-Identifier: GPL-3.0-or-later

//! What weather shows (weather flow design, §3): one forecast (publisher
//! and model) at a time, one quantity of it, and pressure lines over it if
//! asked for. The field layers that are on follow from it.
//!
//! One row in the plugin store keeps what a person picked or downloaded.
//! What is *shown* is worked out from it each time: a picked forecast that
//! is not there (not published again yet, or deleted) stands aside for the
//! newest one without being forgotten, so forecasts coming back at start-up,
//! in any order, change nothing.

use std::collections::BTreeSet;

use dhruva_plugin_protocol::{Bbox, FieldQuantity};

use super::field_render::{FieldLook, Layer, choice_of, layers_of, looks_of};
use super::fields::FieldStore;
use super::store::{PluginStore, ViewRow};
use super::{PluginState, lock};
use crate::engine::Engine;
use crate::error::EngineError;

type Result<T> = std::result::Result<T, EngineError>;

/// The quantity a person chooses on the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WeatherGroup {
    Wind,
    Gust,
    Waves,
    Rain,
    Pressure,
    Current,
}

impl WeatherGroup {
    /// The group a layer's quantity belongs to; `None`: it is drawn with
    /// no group (a wave period).
    pub fn of(q: FieldQuantity) -> Option<WeatherGroup> {
        use FieldQuantity as Q;
        Some(match q {
            Q::WindMps => WeatherGroup::Wind,
            Q::GustMps => WeatherGroup::Gust,
            Q::WaveHeightM | Q::WaveDirMeanFromDeg | Q::WaveDirPeakFromDeg => WeatherGroup::Waves,
            Q::RainRateKgM2S => WeatherGroup::Rain,
            Q::PressureMslPa => WeatherGroup::Pressure,
            Q::CurrentMps => WeatherGroup::Current,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            WeatherGroup::Wind => "wind",
            WeatherGroup::Gust => "gust",
            WeatherGroup::Waves => "waves",
            WeatherGroup::Rain => "rain",
            WeatherGroup::Pressure => "pressure",
            WeatherGroup::Current => "current",
        }
    }

    fn parse(s: &str) -> Option<WeatherGroup> {
        use WeatherGroup as G;
        [G::Wind, G::Gust, G::Waves, G::Rain, G::Pressure, G::Current]
            .into_iter()
            .find(|g| g.as_str() == s)
    }
}

/// One forecast: all the runs of one publisher's model.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherModel {
    pub publisher: String,
    /// The source text the plugin gave ("GFS 0.25° · NOAA").
    pub source: String,
    /// The newest readable run.
    pub dataset: String,
    pub run_ms: i64,
    /// The last step of any run.
    pub until_ms: i64,
    /// The areas of all its runs, date-line parts apart.
    pub areas: Vec<Bbox>,
    pub groups: Vec<WeatherGroup>,
    /// The publishing plugin was stopped by a fault: kept, not updated.
    pub stopped: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeatherView {
    /// The shown forecast first, then the newest run first.
    pub models: Vec<WeatherModel>,
    /// Publisher and source.
    pub shown: Option<(String, String)>,
    pub group: WeatherGroup,
    pub pressure_lines: bool,
    /// `Barbs` or `Shading`.
    pub wind_look: FieldLook,
    pub hidden: bool,
}

/// The view worked out over the layers of the store.
pub(super) struct Resolved {
    models: Vec<Model>,
    /// Index of the shown model.
    shown: Option<usize>,
    group: WeatherGroup,
    pressure_lines: bool,
    wind_look: FieldLook,
    hidden: bool,
    /// What the person wants, kept whether or not it is there now.
    wanted: ViewRow,
}

struct Model {
    publisher: String,
    source: String,
    dataset: String,
    /// (run time, order of arrival) of its newest run.
    newest: (i64, u64),
    run_ms: i64,
    until_ms: i64,
    areas: Vec<Bbox>,
    groups: BTreeSet<WeatherGroup>,
    mean_dir: bool,
}

fn models_of(layers: &[Layer]) -> Vec<Model> {
    let mut models: Vec<Model> = Vec::new();
    for l in layers {
        let Some(group) = WeatherGroup::of(l.quantity) else {
            continue;
        };
        let i = match models
            .iter()
            .position(|m| m.publisher == l.publisher && m.source == l.source)
        {
            Some(i) => i,
            None => {
                models.push(Model {
                    publisher: l.publisher.clone(),
                    source: l.source.clone(),
                    dataset: String::new(),
                    newest: (i64::MIN, 0),
                    run_ms: i64::MIN,
                    until_ms: i64::MIN,
                    areas: Vec::new(),
                    groups: BTreeSet::new(),
                    mean_dir: false,
                });
                models.len() - 1
            }
        };
        let m = &mut models[i];
        m.groups.insert(group);
        m.mean_dir |= l.quantity == FieldQuantity::WaveDirMeanFromDeg;
        for g in &l.runs {
            if g.readable && (g.run_ms, g.newest_gen) > m.newest {
                m.newest = (g.run_ms, g.newest_gen);
                m.run_ms = g.run_ms;
                m.dataset.clone_from(&g.dataset);
            }
            if let Some(last) = g.valid_times.last() {
                m.until_ms = m.until_ms.max(*last);
            }
            for a in &g.areas {
                if !m.areas.contains(a) {
                    m.areas.push(*a);
                }
            }
        }
    }
    // A model none of whose runs can be read still has a row.
    for m in &mut models {
        if m.dataset.is_empty()
            && let Some(l) = layers
                .iter()
                .find(|l| l.publisher == m.publisher && l.source == m.source)
        {
            m.dataset.clone_from(&l.runs[0].dataset);
            m.run_ms = l.runs[0].run_ms;
        }
    }
    models.sort_by(|a, b| {
        b.newest
            .cmp(&a.newest)
            .then_with(|| (&a.publisher, &a.source).cmp(&(&b.publisher, &b.source)))
    });
    models
}

/// The layers a store from before the view had switched on, by model: the
/// newest such model, its quantity and whether pressure was on over it.
fn old_choice(
    prefs: &PluginStore,
    layers: &[Layer],
    models: &[Model],
) -> Option<(usize, WeatherGroup, bool)> {
    let on = |m: &Model| -> BTreeSet<WeatherGroup> {
        layers
            .iter()
            .filter(|l| l.publisher == m.publisher && l.source == m.source)
            .filter(|l| {
                choice_of(prefs, &l.publisher, &l.source, l.quantity, l.level)
                    .is_some_and(|(on, _)| on)
            })
            .filter_map(|l| WeatherGroup::of(l.quantity))
            .collect()
    };
    models.iter().enumerate().find_map(|(i, m)| {
        let groups = on(m);
        let first = *groups.first()?;
        let over = groups.contains(&WeatherGroup::Pressure) && first != WeatherGroup::Pressure;
        Some((i, first, over))
    })
}

pub(super) fn resolve(prefs: Option<&PluginStore>, layers: &[Layer]) -> Resolved {
    let models = models_of(layers);
    let row = prefs.and_then(PluginStore::weather_view_row);
    let (wanted, old) = match row {
        Some(row) => (row, None),
        None => {
            // Nothing picked yet: carry an old store's switches over.
            let old = prefs.and_then(|p| old_choice(p, layers, &models));
            let (chosen, any_on) = prefs.map_or((false, false), PluginStore::old_field_switches);
            let wanted = ViewRow {
                group: old.map_or(WeatherGroup::Wind, |o| o.1).as_str().into(),
                pressure_lines: old.is_some_and(|o| o.2),
                hidden: chosen && !any_on,
                ..ViewRow::default()
            };
            (wanted, old.map(|o| o.0))
        }
    };
    let want_group = WeatherGroup::parse(&wanted.group).unwrap_or(WeatherGroup::Wind);
    let shown = models
        .iter()
        .position(|m| m.publisher == wanted.publisher && m.source == wanted.source)
        .or(old)
        // Else the newest with the wanted quantity, or with wind.
        .or_else(|| models.iter().position(|m| m.groups.contains(&want_group)))
        .or_else(|| {
            models
                .iter()
                .position(|m| m.groups.contains(&WeatherGroup::Wind))
        })
        .or_else(|| (!models.is_empty()).then_some(0));
    let group = shown.map_or(want_group, |i| group_in(&models[i], want_group));
    let wind_look = shown
        .and_then(|_| {
            let looks = looks_of(FieldQuantity::WindMps);
            let stored = FieldLook::parse(&wanted.wind_look).or_else(|| {
                let m = &models[shown?];
                let l = layers.iter().find(|l| {
                    l.publisher == m.publisher
                        && l.source == m.source
                        && l.quantity == FieldQuantity::WindMps
                })?;
                let (_, look) = choice_of(prefs?, &l.publisher, &l.source, l.quantity, l.level)?;
                FieldLook::parse(&look)
            });
            stored.filter(|l| looks.contains(l))
        })
        .or_else(|| FieldLook::parse(&wanted.wind_look))
        .unwrap_or(FieldLook::Barbs);
    Resolved {
        shown,
        group,
        pressure_lines: wanted.pressure_lines,
        wind_look,
        hidden: wanted.hidden,
        wanted,
        models,
    }
}

/// The quantity `m` shows when `want` is asked for.
fn group_in(m: &Model, want: WeatherGroup) -> WeatherGroup {
    [want, WeatherGroup::Wind, WeatherGroup::Current]
        .into_iter()
        .find(|g| m.groups.contains(g))
        .or_else(|| m.groups.first().copied())
        .unwrap_or(want)
}

impl Resolved {
    pub(super) fn is_on(&self, l: &Layer) -> bool {
        let Some(m) = self.shown.map(|i| &self.models[i]) else {
            return false;
        };
        let Some(group) = WeatherGroup::of(l.quantity) else {
            return false;
        };
        // Of two wave directions only the mean one is drawn.
        if l.quantity == FieldQuantity::WaveDirPeakFromDeg && m.mean_dir {
            return false;
        }
        !self.hidden
            && l.publisher == m.publisher
            && l.source == m.source
            && (group == self.group || (self.pressure_lines && group == WeatherGroup::Pressure))
    }

    /// The look `l` is drawn with.
    pub(super) fn look_of(&self, prefs: Option<&PluginStore>, l: &Layer) -> FieldLook {
        if l.quantity == FieldQuantity::WindMps {
            return self.wind_look;
        }
        let looks = looks_of(l.quantity);
        let look = prefs
            .and_then(|p| choice_of(p, &l.publisher, &l.source, l.quantity, l.level))
            .and_then(|(_, look)| FieldLook::parse(&look))
            .filter(|x| looks.contains(x))
            .unwrap_or(looks[0]);
        // Pressure over another quantity is always lines.
        if l.quantity == FieldQuantity::PressureMslPa
            && self.group != WeatherGroup::Pressure
            && look == FieldLook::Shading
        {
            return FieldLook::Isolines;
        }
        look
    }

    /// The row to store for what shows now.
    fn row(&self) -> ViewRow {
        let mut row = self.wanted.clone();
        row.wind_look = self.wind_look.as_str().into();
        row
    }
}

/// A job a press started published `field`: its forecast shows, hidden
/// weather comes back, and the wanted quantity stays.
pub(super) fn downloaded(store: &PluginStore, fields: &FieldStore, publisher: &str, field: &str) {
    let layers = layers_of(fields);
    let Some(source) = fields
        .list_for_layers()
        .into_iter()
        .find(|(i, ..)| i.publisher == publisher && i.id == field)
        .map(|(i, ..)| i.meta.source)
    else {
        return;
    };
    let mut row = resolve(Some(store), &layers).row();
    row.publisher = publisher.into();
    row.source = source;
    row.hidden = false;
    if let Err(e) = store.set_weather_view_row(&row) {
        eprintln!("dhruva: the weather view was not saved: {e}");
    }
}

/// The download is over: the quantity on the chart is now the wanted one (a
/// forecast without the old one showed wind, or current).
pub(super) fn job_ended(store: &PluginStore, fields: &FieldStore, publisher: &str) {
    let Some(mut row) = store.weather_view_row() else {
        return;
    };
    let view = resolve(Some(store), &layers_of(fields));
    let downloaded = view.shown.is_some_and(|i| {
        let m = &view.models[i];
        m.publisher == publisher && m.publisher == row.publisher && m.source == row.source
    });
    if downloaded && row.group != view.group.as_str() {
        row.group = view.group.as_str().into();
        if let Err(e) = store.set_weather_view_row(&row) {
            eprintln!("dhruva: the weather view was not saved: {e}");
        }
    }
}

impl Engine {
    fn resolved(&self) -> Option<Resolved> {
        let m = self.plugin_manager()?;
        Some(resolve(m.store().map(|s| &**s), &layers_of(m.fields())))
    }

    /// What weather shows, and every forecast there is.
    pub fn weather_view(&self) -> WeatherView {
        let Some(v) = self.resolved() else {
            return WeatherView {
                models: Vec::new(),
                shown: None,
                group: WeatherGroup::Wind,
                pressure_lines: false,
                wind_look: FieldLook::Barbs,
                hidden: false,
            };
        };
        let states = self
            .plugin_manager()
            .map(|m| lock(&m.shared.states).clone())
            .unwrap_or_default();
        let shown = v
            .shown
            .map(|i| (v.models[i].publisher.clone(), v.models[i].source.clone()));
        let mut models: Vec<WeatherModel> = v
            .models
            .into_iter()
            .map(|m| WeatherModel {
                stopped: matches!(
                    states.get(&m.publisher),
                    Some(PluginState::Stopped { .. } | PluginState::TurnedOff { .. })
                ),
                publisher: m.publisher,
                source: m.source,
                dataset: m.dataset,
                run_ms: m.run_ms,
                until_ms: m.until_ms,
                areas: m.areas,
                groups: m.groups.into_iter().collect(),
            })
            .collect();
        if let Some(i) = v.shown {
            models[..=i].rotate_right(1);
        }
        WeatherView {
            models,
            shown,
            group: v.group,
            pressure_lines: v.pressure_lines,
            wind_look: v.wind_look,
            hidden: v.hidden,
        }
    }

    /// Change the stored view and put it on the chart.
    fn change_view(
        &self,
        change: impl FnOnce(&Resolved, &mut ViewRow) -> Result<()>,
    ) -> Result<()> {
        let m = self.plugin_mgr()?;
        let store = m
            .store()
            .ok_or_else(|| EngineError::InvalidInput("plugins are not available".into()))?;
        let v = resolve(Some(store), &layers_of(m.fields()));
        let mut row = v.row();
        change(&v, &mut row)?;
        store.set_weather_view_row(&row)?;
        self.view_changed();
        Ok(())
    }

    /// Show this forecast. The quantity stays if it has it.
    pub fn show_weather_model(&self, publisher: &str, source: &str) -> Result<()> {
        self.change_view(|v, row| {
            let m = v
                .models
                .iter()
                .find(|m| m.publisher == publisher && m.source == source)
                .ok_or(EngineError::NotFound)?;
            row.group = group_in(m, v.group).as_str().into();
            row.publisher = publisher.into();
            row.source = source.into();
            row.hidden = false;
            Ok(())
        })
    }

    /// Show this quantity: of the shown forecast if it has it, else of the
    /// newest that does (`NotFound` when none does).
    pub fn show_weather_group(&self, group: WeatherGroup) -> Result<()> {
        self.change_view(|v, row| {
            let has = |m: &&Model| m.groups.contains(&group);
            let m = v
                .shown
                .map(|i| &v.models[i])
                .filter(has)
                .or_else(|| v.models.iter().find(has))
                .ok_or(EngineError::NotFound)?;
            row.publisher.clone_from(&m.publisher);
            row.source.clone_from(&m.source);
            row.group = group.as_str().into();
            row.hidden = false;
            Ok(())
        })
    }

    pub fn set_pressure_lines(&self, on: bool) -> Result<()> {
        self.change_view(|_, row| {
            row.pressure_lines = on;
            Ok(())
        })
    }

    /// Wind as barbs or as colours.
    pub fn set_wind_look(&self, look: FieldLook) -> Result<()> {
        if !matches!(look, FieldLook::Barbs | FieldLook::Shading) {
            return Err(EngineError::InvalidInput(format!(
                "wind is barbs or colours, not {}",
                look.as_str()
            )));
        }
        self.store_wind_look(look)
    }

    pub(super) fn store_wind_look(&self, look: FieldLook) -> Result<()> {
        self.change_view(|_, row| {
            row.wind_look = look.as_str().into();
            Ok(())
        })
    }

    /// Take the weather off the chart, or put it back.
    pub fn set_weather_hidden(&self, hidden: bool) -> Result<()> {
        self.change_view(|_, row| {
            row.hidden = hidden;
            Ok(())
        })
    }
}
