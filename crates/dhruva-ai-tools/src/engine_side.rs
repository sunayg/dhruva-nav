// SPDX-License-Identifier: GPL-3.0-or-later

//! What an engine with plugins tells an AI app: the downloaded weather, the
//! plugin tools and how a run stands. An open Dhruva answers with this, and
//! so does the MCP server from its copy of the plugins while Dhruva is
//! closed: both say the same.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::time::Instant;

use dhruva_core::{LatLon, M_PER_NM};
use dhruva_engine::Engine;
use dhruva_engine::plugins::assist::{AssistPlugin, AssistRefused, AssistState, RunForecast};
use dhruva_engine::plugins::forecast::ForecastValue;
use dhruva_plugin_protocol::{FieldLevel, FieldQuantity, HostError};
use uuid::Uuid;

use crate::gate::AppGrant;
use crate::live::words::{
    MAX_PLUGIN_LIST_BYTES, MAX_WEATHER_ASKS, MAX_WEATHER_BYTES, NEEDS_BOTH, NEEDS_POSITION,
    NEEDS_ROUTES, NEEDS_YES, NO_SUCH_RUN, NO_SUCH_TOOL, NOT_SWITCHED_ON, PLUGIN_BROKE,
    PLUGIN_BROKEN, PLUGIN_BUSY, PLUGIN_LATE, PLUGIN_NOT_RUNNING, PLUGIN_PERSON, PLUGIN_REFUSED,
    PLUGIN_STOPPED, TOO_MANY_PLACES, TOO_MUCH_WEATHER,
};
use crate::live::{
    ForecastNow, LeftOut, No, PluginNow, PluginsNow, RunNow, Told, ToolNow, WeatherAsk, WeatherNow,
    WeatherValue,
};

/// Runs remembered for one app: the engine keeps 8 ended ones, and one goes.
const RUNS_PER_APP: usize = 9;

/// Where the run numbers told to apps start: somewhere else each time, so
/// that a number from before a restart names no other run.
pub fn run_base() -> u64 {
    u64::from(Uuid::new_v4().as_fields().0)
}

/// The runs apps started, by the number the app was told: which app, and with
/// which plugin.
pub type Runs = BTreeMap<u64, (Uuid, String)>;

/// Remember a run. One app's runs never push out another's.
pub fn remember_run(runs: &mut Runs, run: u64, app: Uuid, plugin: &str) {
    let mut its = runs.iter().filter(|(_, (of, _))| *of == app);
    let oldest = its.next().map(|(run, _)| *run);
    if its.count() + 1 >= RUNS_PER_APP
        && let Some(oldest) = oldest
    {
        runs.remove(&oldest);
    }
    runs.insert(run, (app, plugin.to_string()));
}

/// Forget the runs of `app` with `plugin`; their numbers.
pub fn take_runs(runs: &mut Runs, app: Uuid, plugin: &str) -> Vec<u64> {
    let its: Vec<u64> = runs
        .iter()
        .filter(|(_, (of, with))| *of == app && with == plugin)
        .map(|(run, _)| *run)
        .collect();
    its.iter().for_each(|run| {
        runs.remove(run);
    });
    its
}

/// The most characters of a forecast's source.
const MAX_SOURCE_CHARS: usize = 200;
/// Said for a run that failed while its plugin is not running.
const STOPPED: &str = "The plugin stopped or broke.";

/// The downloaded weather at each place and time.
pub fn weather(engine: &Engine, asks: &[WeatherAsk], until: Instant) -> Result<Told, No> {
    if asks.len() > MAX_WEATHER_ASKS {
        return Err(refused(TOO_MANY_PLACES));
    }
    let asks: Vec<(LatLon, i64)> = asks
        .iter()
        .map(|a| {
            let at = LatLon {
                lat: a.lat_deg,
                lon: a.lon_deg,
            };
            (at, a.time_ms)
        })
        .collect();
    let now = match engine.downloaded_weather(&asks, until) {
        Ok(found) => WeatherNow {
            // A plugin that is switched off takes its fields with it, so
            // only an empty answer can be for that reason.
            available: !found.values.is_empty() || engine.plugins_may_publish(),
            plugins_on: engine.plugins_master_on(),
            values: found.values.iter().map(weather_value).collect(),
            unreadable: found.unreadable,
            last_valid_ms: engine
                .forecasts_on_hand()
                .iter()
                .map(|f| f.last_valid_ms)
                .max(),
        },
        Err(HostError::Unavailable(_)) => WeatherNow {
            available: false,
            plugins_on: engine.plugins_master_on(),
            values: Vec::new(),
            unreadable: 0,
            last_valid_ms: None,
        },
        Err(HostError::Busy) => return Err(No::Busy),
        Err(HostError::InvalidInput(why)) => return Err(No::Refused(why)),
        Err(_) => return Err(No::Failed),
    };
    let told = Told::Weather(now);
    match serde_json::to_vec(&told) {
        Ok(bytes) if bytes.len() <= MAX_WEATHER_BYTES => Ok(told),
        Ok(_) => Err(refused(TOO_MUCH_WEATHER)),
        Err(_) => Err(No::Failed),
    }
}

fn tenths(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// The direction of a vector, in degrees true, 0 to 360.
fn towards(east: f64, north: f64) -> f64 {
    tenths(east.atan2(north) * 180.0 / PI).rem_euclid(360.0)
}

/// A forecast value as the app shows it, with the unit in its name. Wind is
/// said by where it comes from, a current by where it goes, waves and swell
/// by where they come from.
pub fn weather_value(v: &ForecastValue) -> WeatherValue {
    use FieldQuantity as Q;
    let kn = |mps: f64| mps * 3600.0 / M_PER_NM;
    let a = f64::from(v.values.first().copied().unwrap_or_default());
    let b = f64::from(v.values.get(1).copied().unwrap_or_default());
    let speed = tenths(kn(a.hypot(b)));
    // Under half a knot there is no direction worth a number.
    let moving = kn(a.hypot(b)) >= 0.5;
    let (what, value) = match v.quantity {
        Q::WindMps => ("wind_speed_kn", speed),
        Q::CurrentMps => ("current_speed_kn", speed),
        Q::GustMps => ("gust_speed_kn", tenths(kn(a))),
        Q::PressureMslPa => ("pressure_msl_hpa", tenths(a / 100.0)),
        Q::WaveHeightM => ("wave_height_m", tenths(a)),
        Q::WaveDirMeanFromDeg => ("wave_from_deg_true", tenths(a)),
        Q::WaveDirPeakFromDeg => ("wave_peak_from_deg_true", tenths(a)),
        Q::WavePeriodMeanS => ("wave_period_s", tenths(a)),
        Q::WavePeriodPeakS => ("wave_peak_period_s", tenths(a)),
        Q::WindWaveHeightM => ("wind_wave_height_m", tenths(a)),
        Q::WindWaveDirFromDeg => ("wind_wave_from_deg_true", tenths(a)),
        Q::WindWavePeriodS => ("wind_wave_period_s", tenths(a)),
        Q::SwellHeightM => ("swell_height_m", tenths(a)),
        Q::SwellDirFromDeg => ("swell_from_deg_true", tenths(a)),
        Q::SwellPeriodS => ("swell_period_s", tenths(a)),
        Q::RainRateKgM2S => ("rain_mm_per_h", tenths(a * 3600.0)),
        Q::AirTemperatureK => ("air_temperature_c", tenths(a - 273.15)),
        Q::SeaTemperatureK => ("sea_temperature_c", tenths(a - 273.15)),
        Q::CapeJKg => ("cape_j_per_kg", tenths(a)),
        Q::CloudCoverPct => ("cloud_cover_pct", tenths(a)),
    };
    let from_deg = match v.quantity {
        Q::WindMps => moving.then(|| towards(-a, -b)),
        q if q.is_angle() => Some(value),
        _ => None,
    };
    let towards_deg = (v.quantity == Q::CurrentMps && moving).then(|| towards(a, b));
    let level = match v.level {
        FieldLevel::Surface => "surface".to_string(),
        FieldLevel::HeightM(m) => format!("{m} m"),
        FieldLevel::LevelHpa(p) => format!("{p} hPa"),
        FieldLevel::Sequence(n) => format!("swell {n}"),
    };
    WeatherValue {
        ask: v.ask,
        what: what.to_string(),
        value,
        from_deg,
        towards_deg,
        level,
        source: format!("{} ({})", v.source, v.publisher)
            .chars()
            .take(MAX_SOURCE_CHARS)
            .collect(),
        run_ms: v.run_time_ms,
    }
}

/// Whether an app may use a plugin now.
pub enum May {
    Yes(AssistPlugin),
    /// Switched on for it, but the plugin is not running: nothing to check
    /// it against.
    NotRunning,
    /// Why not.
    No(&'static str),
}

/// `facts`: the running plugins, just read.
pub fn switched(app: &AppGrant, id: &str, facts: &[AssistPlugin]) -> May {
    match facts.iter().find(|p| p.id == id) {
        Some(p) if app.may_use(&p.id, p.key.as_deref(), p.needs_position, p.needs_routes) => {
            May::Yes(p.clone())
        }
        // Switched on for it: what it lacks may be told.
        Some(p) if app.plugins.iter().any(|g| g.id == p.id && g.key == p.key) => {
            let position = p.needs_position && !app.allow.position;
            let routes = p.needs_routes && !app.allow.routes;
            May::No(match (position, routes) {
                (true, true) => NEEDS_BOTH,
                (true, false) => NEEDS_POSITION,
                _ => NEEDS_ROUTES,
            })
        }
        Some(_) => May::No(NOT_SWITCHED_ON),
        None if app.plugins.iter().any(|p| p.id == id) => May::NotRunning,
        None => May::No(NOT_SWITCHED_ON),
    }
}

fn refused(why: &str) -> No {
    No::Refused(why.to_string())
}

/// The running plugin, if the app may use it now.
pub fn usable(may: May) -> Result<AssistPlugin, No> {
    match may {
        May::Yes(p) => Ok(p),
        May::NotRunning => Err(refused(PLUGIN_NOT_RUNNING)),
        May::No(why) => Err(refused(why)),
    }
}

/// Why the engine did not take a run or a question.
pub fn not_run(why: AssistRefused) -> No {
    match why {
        AssistRefused::NoSuchTool => refused(NO_SUCH_TOOL),
        AssistRefused::NotRunning => refused(PLUGIN_NOT_RUNNING),
        AssistRefused::Busy => refused(PLUGIN_BUSY),
        AssistRefused::Blocked => refused(PLUGIN_BROKEN),
        AssistRefused::NeedsYes => refused(NEEDS_YES),
        // A network tool is never run here.
        AssistRefused::InternetOff => refused(PLUGIN_REFUSED),
        AssistRefused::Bad(why) => No::Refused(why),
        AssistRefused::Plugin(why) => No::Plugin(why),
        AssistRefused::Person => refused(PLUGIN_PERSON),
        AssistRefused::TooLate => refused(PLUGIN_LATE),
        AssistRefused::Stopped => refused(PLUGIN_STOPPED),
        AssistRefused::Broke => refused(PLUGIN_BROKE),
    }
}

/// A plugin's tools without their schemas.
fn listed(p: &AssistPlugin) -> PluginNow {
    PluginNow {
        id: p.id.clone(),
        name: p.name.clone(),
        tools: p
            .tools
            .iter()
            .map(|t| ToolNow {
                name: t.name.clone(),
                description: t.description.clone(),
                needs_yes: t.uses_network,
                input_schema: None,
            })
            .collect(),
    }
}

/// The plugins `app` may use, without the schemas of their tools. Those that
/// don't fit are given by id and name.
pub fn plugin_list(app: &AppGrant, facts: &[AssistPlugin]) -> Result<PluginsNow, No> {
    let mut list = PluginsNow {
        plugins: Vec::new(),
        left_out: Vec::new(),
    };
    let mut bytes = 0;
    for p in facts {
        if p.blocked || !matches!(switched(app, &p.id, facts), May::Yes(_)) {
            continue;
        }
        let plugin = listed(p);
        let size = serde_json::to_vec(&plugin).map_err(|_| No::Failed)?.len();
        if bytes + size > MAX_PLUGIN_LIST_BYTES {
            list.left_out.push(LeftOut {
                id: plugin.id,
                name: plugin.name,
            });
        } else {
            bytes += size;
            list.plugins.push(plugin);
        }
    }
    Ok(list)
}

/// One plugin, asked for by its id: it needs no list.
pub fn plugin_one(plugin: &AssistPlugin) -> Result<PluginNow, No> {
    if plugin.blocked {
        return Err(refused(PLUGIN_BROKEN));
    }
    Ok(listed(plugin))
}

/// One tool with the schema of its arguments.
pub fn tool_now(plugin: &AssistPlugin, tool: &str) -> Result<ToolNow, No> {
    if plugin.blocked {
        return Err(refused(PLUGIN_BROKEN));
    }
    let tool = plugin.tools.iter().find(|t| t.name == tool);
    let tool = tool.ok_or_else(|| refused(NO_SUCH_TOOL))?;
    Ok(ToolNow {
        name: tool.name.clone(),
        description: tool.description.clone(),
        needs_yes: tool.uses_network,
        input_schema: serde_json::from_str(&tool.input_schema).ok(),
    })
}

/// A run that was just started.
pub fn started(run: u64) -> RunNow {
    RunNow {
        run,
        running: true,
        text: String::new(),
        answer: None,
        failed: None,
        forecasts: Vec::new(),
    }
}

/// How a run stands. `running`: its plugin is running; one that is not can't
/// be checked, and none of its words are told.
pub fn run_now(
    run: u64,
    state: AssistState,
    forecasts: Vec<RunForecast>,
    running: bool,
) -> Result<RunNow, No> {
    let mut now = started(run);
    now.running = false;
    match state {
        AssistState::Running { text } => {
            now.running = true;
            if running {
                now.text = text;
            }
        }
        AssistState::Done(answer) if running => {
            now.answer = Some(answer);
            now.forecasts = forecasts
                .into_iter()
                .map(|f| ForecastNow {
                    source: f.source,
                    run_ms: f.run_time_ms,
                    last_valid_ms: f.last_valid_ms,
                })
                .collect();
        }
        AssistState::Done(_) => return Err(refused(PLUGIN_NOT_RUNNING)),
        AssistState::Failed(why) => {
            now.failed = Some(if running { why } else { STOPPED.to_string() });
        }
        AssistState::Gone => return Err(refused(NO_SUCH_RUN)),
    }
    Ok(now)
}
