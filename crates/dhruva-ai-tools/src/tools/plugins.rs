// SPDX-License-Identifier: GPL-3.0-or-later

//! The tools of Dhruva's plugins: `plugin_tools`, `plugin_run` and
//! `plugin_result`. An open Dhruva answers; with Dhruva closed the server's
//! own copy of the plugins does, and the same way. A download is only ever a
//! draft that a person says yes to in Dhruva.
//!
//! Everything a plugin wrote goes out under `data_from_plugin`.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use dhruva_engine::Engine;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::live::{CLOSED, Source, ask, how_long, told};
use super::propose::{MUST_OPEN_DOWNLOAD, propose};
use super::{Answer, Ctx, Dhruva, NAVIGATION, ToolError, clean, is_cut, round, text, utc};
use crate::drafts_box::Proposal;
use crate::engine_side::{
    May, Runs, not_run, plugin_list, plugin_one, remember_run, run_base, run_now, started,
    switched, take_runs, tool_now, usable, weather,
};
use crate::gate::AppGrant;
use crate::live::words::{NO_SUCH_RUN, NOT_SWITCHED_ON, PLUGIN_REFUSED};
use crate::live::{Ask, No, PluginsNow, Reached, RunNow, Told, ToolNow, dhruva_listens};
use crate::reader::PluginsNotReady;
use crate::vpn::apps_in;

/// How long `plugin_run` waits for the answer.
const RUN_WAIT: Duration = Duration::from_secs(15);
/// How often it asks for it.
const POLL: Duration = Duration::from_millis(500);
/// Kept back from the call, so that what was found still reaches the app.
const MARGIN: Duration = Duration::from_millis(1500);
/// Runs of the copy are numbered from here, so that none is taken for a run
/// of an open Dhruva.
const COPY_RUNS: u64 = 1 << 40;
const DAY_S: i64 = 24 * 3600;
/// How far ahead of the clock a forecast's time may be.
const AHEAD_S: i64 = 60;

const NOT_ALL_FIT: &str = "Not all plugins fit here. Ask for one by its id.";
const NO_TOOLS: &str = "No plugin offers tools to AI apps. A plugin may need an update.";
const PREPARING: &str = "Still preparing the plugins. Ask again in a minute.";
const NOT_COPIED: &str = "The plugins can't be copied.";
const CANT_RUN: &str = "The plugins can't run while Dhruva is closed.";
/// Said for a run of the copy while Dhruva is open.
const OPENED: &str = "Dhruva has opened. Ask again.";
pub(super) const INCOMPLETE: &str = "The list of forecasts may not be complete.";
const OLD: &str = "This forecast is old. Get a new one in Dhruva before you rely on it.";
const SOME_OLD: &str =
    "Some of these forecasts are old. Get new ones in Dhruva before you rely on them.";
const CLOCK: &str = "This computer's clock may be wrong: a forecast is dated later than now.";
const ENDED: &str = "These forecasts end before now.";
const ON_HAND: &str = "Forecasts on hand. Dhruva can't tell which one the plugin used \
     unless its answer says so.";
const NOT_CHECKED: &str = "Not checked by Dhruva. Use check_route or propose_route.";
const ASK_RESULT: &str = "Ask plugin_result with this run number.";
const FROM_OPEN: &str = "A plugin in Dhruva, open on this computer.";
const FROM_COPY: &str = "A plugin running in Dhruva's MCP server, on a copy.";

/// The runs started in the server's copy of the plugins.
#[derive(Debug)]
pub struct ClosedRuns {
    runs: Mutex<Runs>,
    /// The number an app is told for the engine's run 0.
    base: u64,
}

impl Default for ClosedRuns {
    fn default() -> ClosedRuns {
        ClosedRuns {
            runs: Mutex::default(),
            base: COPY_RUNS + run_base(),
        }
    }
}

impl ClosedRuns {
    fn lock(&self) -> MutexGuard<'_, Runs> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginToolsArgs {
    /// A plugin's id, to get the arguments of its tools.
    #[serde(default)]
    pub plugin: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginRunArgs {
    /// The plugin's id, from plugin_tools.
    pub plugin: String,
    /// The tool's name, from plugin_tools.
    pub tool: String,
    /// The tool's arguments, as its schema says.
    #[serde(default)]
    pub args: Map<String, Value>,
    /// For a download: what the person should know, at most 300 characters.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginResultArgs {
    /// The run's number, from plugin_run.
    pub run: u64,
}

/// The first words of an answer from the copy.
pub(super) fn closed_line(taken: DateTime<Utc>) -> String {
    format!(
        "Dhruva is closed. These are its forecasts as saved, read {}.",
        taken.format("%Y-%m-%dT%H:%MZ")
    )
}

/// The first words of an answer from the copy that holds no forecast.
fn copy_line(taken: DateTime<Utc>) -> String {
    format!(
        "Dhruva is closed. This is its plugins' copy, read {}.",
        taken.format("%Y-%m-%dT%H:%MZ")
    )
}

/// How old the forecasts are, and what is wrong with them. `runs`: the run
/// time of each; `last_valid_ms`: the latest time any of them speaks of.
pub(super) fn freshness(now_ms: i64, runs: &[i64], last_valid_ms: Option<i64>) -> Vec<String> {
    if runs.is_empty() {
        return Vec::new();
    }
    let ages = runs.iter().map(|run| now_ms.saturating_sub(*run) / 1000);
    // A forecast dated ahead of the clock has no age to give.
    let known = ages.clone().filter(|s| *s >= -AHEAD_S).map(|s| s.max(0));
    let mut said = Vec::new();
    if let (Some(newest), Some(oldest)) = (known.clone().min(), known.clone().max()) {
        said.push(if how_long(newest) == how_long(oldest) {
            format!("The forecast is {} old.", how_long(newest))
        } else {
            format!(
                "The newest forecast is {} old, the oldest {}.",
                how_long(newest),
                how_long(oldest)
            )
        });
        if oldest > DAY_S {
            let old = if runs.len() == 1 { OLD } else { SOME_OLD };
            said.push(old.to_string());
        }
    }
    if ages.min().is_some_and(|s| s < -AHEAD_S) {
        said.push(CLOCK.to_string());
    }
    if last_valid_ms.is_some_and(|last| last < now_ms) {
        said.push(ENDED.to_string());
    }
    said
}

/// Something a plugin wrote, fit to pass on: every text in it cleaned and at
/// most 500 characters.
fn cleaned(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(clean(s)),
        Value::Array(a) => Value::Array(a.iter().map(cleaned).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (clean(k), cleaned(v))).collect()),
        other => other.clone(),
    }
}

/// The age of a forecast in hours. None for one dated ahead of the clock by
/// more than a little: it has no age.
pub(super) fn age_h(now_ms: i64, run_ms: i64) -> Option<f64> {
    let s = now_ms.saturating_sub(run_ms) / 1000;
    (s >= -AHEAD_S).then(|| round(s.max(0) as f64 / 3600.0, 1))
}

/// Text longer than this may spell out a route.
const LONG_TEXT: usize = 200;

/// Whether an answer may hold places, which may be a route: a number, in
/// any form, a key about places, or a long text.
fn may_hold_places(v: &Value) -> bool {
    match v {
        Value::Number(_) => true,
        Value::String(s) => s.chars().any(|c| c.is_numeric()) || s.chars().nth(LONG_TEXT).is_some(),
        Value::Array(a) => a.iter().any(may_hold_places),
        Value::Object(o) => o.iter().any(|(k, v)| {
            let k = k.to_ascii_lowercase();
            k.starts_with("lat") || k.contains("route") || k == "coordinates" || may_hold_places(v)
        }),
        _ => false,
    }
}

/// Whether [`cleaned`] cut a text short.
fn cut(v: &Value) -> bool {
    match v {
        Value::String(s) => is_cut(s),
        Value::Array(a) => a.iter().any(cut),
        Value::Object(o) => o.iter().any(|(k, v)| is_cut(k) || cut(v)),
        _ => false,
    }
}

/// The answer to a call that a plugin refused, in its words.
pub(crate) fn plugin_refusal(why: &str) -> String {
    let mut data = json!({ "why": clean(why) });
    if is_cut(why) {
        data["text_cut"] = Value::Bool(true);
    }
    json!({ "refused": PLUGIN_REFUSED, "data_from_plugin": data }).to_string()
}

fn refused(why: &str) -> ToolError {
    ToolError::Refused(why.to_string())
}

/// The app as Dhruva's list has it now.
fn grant_now(d: &Dhruva) -> Result<AppGrant, ToolError> {
    apps_in(d.data)
        .ok()
        .into_iter()
        .flatten()
        .find(|a| a.id == d.app.id && a.key_sha256 == d.app.key_sha256)
        .ok_or_else(|| refused(NOT_SWITCHED_ON))
}

fn on_copy<T>(ctx: &Ctx, f: impl FnOnce(&Engine) -> T) -> Result<T, ToolError> {
    ctx.reader.with_plugins(f).ok_or_else(|| refused(PREPARING))
}

/// Why Dhruva, or the copy, did not do it.
fn no(why: No) -> ToolError {
    match told(Reached::No(why), CLOSED) {
        Err(e) => e,
        Ok(_) => ToolError::Failed("Dhruva told and refused.".into()),
    }
}

/// What an open Dhruva said. It knows nothing of a run in the server's copy:
/// that one is not lost, so the app is told why it can't have it now.
fn from_dhruva(d: &Dhruva, what: &Ask, got: Reached) -> Result<Told, ToolError> {
    if let Ask::PluginResult { run } = what
        && matches!(&got, Reached::No(No::Refused(why)) if why == NO_SUCH_RUN)
        && d.runs
            .lock()
            .get(run)
            .is_some_and(|(app, _)| *app == d.app.id)
    {
        return Err(refused(OPENED));
    }
    told(got, CLOSED)
}

/// Ask an open Dhruva. With Dhruva closed, ask the copy of its plugins; the
/// second value says when its files were read.
pub(super) fn either(ctx: &Ctx, what: Ask) -> Result<(Told, Option<DateTime<Utc>>), ToolError> {
    let closed = || ToolError::NotReady(CLOSED.to_string());
    let Some(d) = &ctx.dhruva else {
        return Err(closed());
    };
    let got = ask(d, &what);
    // A computer without Dhruva has no plugins to copy.
    if got != Reached::Closed || !ctx.saved.is_some_and(|s| s.exists()) {
        return from_dhruva(d, &what, got).map(|told| (told, None));
    }
    // An app with no plugin switched on gets nothing copied, and no name.
    if d.app.plugins.is_empty() {
        match &what {
            Ask::Plugins => {
                let none = PluginsNow {
                    plugins: Vec::new(),
                    left_out: Vec::new(),
                };
                // Nothing was read: the answer says nothing of the copy.
                return Ok((Told::Plugins(none), None));
            }
            Ask::Weather(_) => {}
            _ => return Err(refused(NOT_SWITCHED_ON)),
        }
    }
    let end = d.until - MARGIN.min(d.until.saturating_duration_since(Instant::now()) / 4);
    let wait = end.saturating_duration_since(Instant::now());
    let taken = match ctx.reader.plugins_ready(&|| dhruva_listens(d.data), wait) {
        Ok(taken) => taken,
        // It opened meanwhile: it answers.
        Err(PluginsNotReady::DhruvaIsOpen) => {
            let got = ask(d, &what);
            return from_dhruva(d, &what, got).map(|told| (told, None));
        }
        Err(PluginsNotReady::Preparing) => return Err(refused(PREPARING)),
        // Why one plugin was left out names it: not for every app.
        Err(PluginsNotReady::None(why)) => {
            return Err(refused(if why.starts_with("No plugin could be copied.") {
                NOT_COPIED
            } else if why.contains(['/', '\\']) {
                CANT_RUN
            } else {
                &why
            }));
        }
    };
    from_copy(ctx, d, what, end).map(|told| (told, Some(taken)))
}

/// The copy's answer, once it is ready.
fn from_copy(ctx: &Ctx, d: &Dhruva, what: Ask, end: Instant) -> Result<Told, ToolError> {
    match what {
        Ask::Weather(asks) => on_copy(ctx, |e| weather(e, &asks, end))?.map_err(no),
        Ask::Plugins => {
            let facts = on_copy(ctx, Engine::assist_plugins)?;
            plugin_list(&grant_now(d)?, &facts)
                .map(Told::Plugins)
                .map_err(no)
        }
        Ask::PluginOne { plugin } => {
            let p = may_use_copy(ctx, d, &plugin)?;
            plugin_one(&p).map(Told::PluginOne).map_err(no)
        }
        Ask::PluginTool { plugin, tool } => {
            let p = may_use_copy(ctx, d, &plugin)?;
            tool_now(&p, &tool).map(Told::PluginTool).map_err(no)
        }
        Ask::PluginRun { plugin, tool, args } => {
            let p = may_use_copy(ctx, d, &plugin)?;
            if tool_now(&p, &tool).map_err(no)?.needs_yes {
                return Err(refused(MUST_OPEN_DOWNLOAD));
            }
            let app = d.app.id;
            let run = on_copy(ctx, |e| {
                e.assist_start(app, &plugin, &tool, &args.to_string())
            })?
            .map_err(|why| no(not_run(why)))?;
            let run = d.runs.base + run;
            remember_run(&mut d.runs.lock(), run, app, &plugin);
            // Taken away while the run was being started.
            if let Err(e) = may_use_copy(ctx, d, &plugin) {
                cancel_runs(ctx, d, &plugin);
                return Err(e);
            }
            Ok(Told::Run(started(run)))
        }
        Ask::PluginResult { run } => copy_result(ctx, d, run).map(Told::Run),
        Ask::Boat | Ask::Alarms | Ask::Draft { .. } => Err(ToolError::NotReady(CLOSED.to_string())),
    }
}

/// The plugin of the copy, if the app may use it now: the facts it was copied
/// with and the list are read again.
fn may_use_copy(
    ctx: &Ctx,
    d: &Dhruva,
    plugin: &str,
) -> Result<dhruva_engine::plugins::assist::AssistPlugin, ToolError> {
    let facts = on_copy(ctx, Engine::assist_plugins)?;
    usable(switched(&grant_now(d)?, plugin, &facts)).map_err(no)
}

/// Cancel the app's runs with this plugin, and no others.
fn cancel_runs(ctx: &Ctx, d: &Dhruva, plugin: &str) {
    let app = d.app.id;
    let gone = take_runs(&mut d.runs.lock(), app, plugin);
    let _ = ctx.reader.with_plugins(|e| {
        for run in gone {
            e.assist_cancel_run(app, run - d.runs.base);
        }
    });
}

/// How a run of the copy stands.
fn copy_result(ctx: &Ctx, d: &Dhruva, run: u64) -> Result<RunNow, ToolError> {
    let app = d.app.id;
    let plugin = match d.runs.lock().get(&run) {
        Some((of, plugin)) if *of == app => plugin.clone(),
        _ => return Err(refused(NO_SUCH_RUN)),
    };
    let (state, forecasts) = on_copy(ctx, |e| {
        (
            e.assist_state(app, run - d.runs.base),
            e.forecasts_on_hand(),
        )
    })?;
    // After reading, so that nothing read is told once it is taken away.
    let facts = on_copy(ctx, Engine::assist_plugins)?;
    let running = match switched(&grant_now(d)?, &plugin, &facts) {
        May::Yes(_) => true,
        May::NotRunning => false,
        May::No(_) => {
            cancel_runs(ctx, d, &plugin);
            return Err(refused(NOT_SWITCHED_ON));
        }
    };
    run_now(run, state, forecasts, running).map_err(no)
}

#[derive(Serialize)]
struct Listed {
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    data_from_plugin: Value,
    note: &'static str,
}

fn tool_value(t: &ToolNow) -> Value {
    let mut tool = json!({
        "name": clean(&t.name),
        "description": clean(&t.description),
        "a_person_is_asked": t.needs_yes,
    });
    let mut was_cut = is_cut(&t.name) || is_cut(&t.description);
    if let Some(schema) = &t.input_schema {
        tool["args_schema"] = cleaned(schema);
        was_cut |= cut(schema);
    }
    if was_cut {
        tool["text_cut"] = Value::Bool(true);
    }
    tool
}

fn plugin_value(id: &str, name: &str, tools: Option<Vec<Value>>) -> Value {
    let mut plugin = json!({ "id": clean(id), "name": clean(name) });
    if let Some(tools) = tools {
        plugin["tools"] = Value::Array(tools);
    }
    if is_cut(name) {
        plugin["text_cut"] = Value::Bool(true);
    }
    plugin
}

fn listing(
    taken: Option<DateTime<Utc>>,
    message: Option<String>,
    data_from_plugin: Value,
) -> Result<Answer, ToolError> {
    text(&Listed {
        summary: taken.map(copy_line),
        message,
        data_from_plugin,
        note: NAVIGATION,
    })
}

/// Why none of the plugins switched on for the app is listed.
fn why_none(ctx: &Ctx) -> Result<String, ToolError> {
    let Some(d) = ctx.dhruva.as_ref().filter(|d| !d.app.plugins.is_empty()) else {
        return Ok(NOT_SWITCHED_ON.to_string());
    };
    let mut why: Vec<String> = Vec::new();
    for g in &d.app.plugins {
        let what = Ask::PluginOne {
            plugin: g.id.clone(),
        };
        match either(ctx, what) {
            Ok(_) => {}
            Err(ToolError::Refused(one)) => {
                if !why.contains(&one) {
                    why.push(one);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(if why.is_empty() {
        NO_TOOLS.to_string()
    } else {
        why.join(" ")
    })
}

pub fn plugin_tools(ctx: &Ctx, args: PluginToolsArgs) -> Result<Answer, ToolError> {
    let Some(wanted) = args.plugin else {
        let (Told::Plugins(list), taken) = either(ctx, Ask::Plugins)? else {
            return Err(ToolError::NotReady(super::NO_ANSWER.into()));
        };
        let message = if !list.left_out.is_empty() {
            Some(NOT_ALL_FIT.to_string())
        } else if list.plugins.is_empty() {
            Some(why_none(ctx)?)
        } else {
            None
        };
        let plugins: Vec<Value> = list
            .plugins
            .iter()
            .map(|p| {
                let tools = p.tools.iter().map(tool_value).collect();
                plugin_value(&p.id, &p.name, Some(tools))
            })
            .collect();
        let mut data = json!({ "plugins": plugins });
        if !list.left_out.is_empty() {
            let left_out = list.left_out.iter();
            data["not_listed_for_room"] = left_out
                .map(|p| plugin_value(&p.id, &p.name, None))
                .collect();
        }
        return listing(taken, message, data);
    };
    // One plugin's tools, each with its schema. The list is not needed.
    let what = Ask::PluginOne {
        plugin: wanted.clone(),
    };
    let (Told::PluginOne(plugin), taken) = either(ctx, what)? else {
        return Err(ToolError::NotReady(super::NO_ANSWER.into()));
    };
    let mut tools = Vec::new();
    for t in &plugin.tools {
        let what = Ask::PluginTool {
            plugin: wanted.clone(),
            tool: t.name.clone(),
        };
        let (Told::PluginTool(t), _) = either(ctx, what)? else {
            return Err(ToolError::NotReady(super::NO_ANSWER.into()));
        };
        tools.push(tool_value(&t));
    }
    let plugin = plugin_value(&plugin.id, &plugin.name, Some(tools));
    listing(taken, None, json!({ "plugins": [plugin] }))
}

#[derive(Serialize)]
struct OnHand {
    data_from_plugin: Source,
    run_utc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    age_h: Option<f64>,
}

#[derive(Serialize)]
struct Run {
    #[serde(skip_serializing_if = "String::is_empty")]
    summary: String,
    run: u64,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
    data_from_plugin: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    forecasts_on_hand: Option<&'static str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    forecasts: Vec<OnHand>,
    #[serde(skip_serializing_if = "Option::is_none")]
    route_note: Option<&'static str>,
    source: &'static str,
    read_utc: String,
    note: &'static str,
}

fn run_answer(ctx: &Ctx, now: RunNow, taken: Option<DateTime<Utc>>) -> Result<Answer, ToolError> {
    let at = Utc::now();
    let now_ms = at.timestamp_millis();
    let runs: Vec<i64> = now.forecasts.iter().map(|f| f.run_ms).collect();
    let last = now.forecasts.iter().map(|f| f.last_valid_ms).max();
    let line = if runs.is_empty() {
        copy_line
    } else {
        closed_line
    };
    let mut summary: Vec<String> = taken.map(line).into_iter().collect();
    summary.extend(freshness(now_ms, &runs, last));
    // Only the copy may have stopped putting its forecasts back.
    if now.run >= COPY_RUNS && ctx.reader.forecasts_incomplete() {
        summary.push(INCOMPLETE.to_string());
    }
    let mut data = Map::new();
    let route_note = now.answer.as_ref().filter(|a| may_hold_places(a));
    let route_note = route_note.map(|_| NOT_CHECKED);
    let state = if now.running {
        if !now.text.is_empty() {
            data.insert("progress".into(), Value::String(clean(&now.text)));
            if is_cut(&now.text) {
                data.insert("text_cut".into(), Value::Bool(true));
            }
        }
        "running"
    } else if let Some(why) = &now.failed {
        data.insert("error".into(), Value::String(clean(why)));
        if is_cut(why) {
            data.insert("text_cut".into(), Value::Bool(true));
        }
        "failed"
    } else {
        if let Some(answer) = &now.answer {
            data.insert("answer".into(), cleaned(answer));
            if cut(answer) {
                data.insert("text_cut".into(), Value::Bool(true));
            }
        }
        "done"
    };
    text(&Run {
        summary: summary.join(" "),
        run: now.run,
        state,
        message: now.running.then_some(ASK_RESULT),
        data_from_plugin: Value::Object(data),
        forecasts_on_hand: (!now.forecasts.is_empty()).then_some(ON_HAND),
        forecasts: now
            .forecasts
            .iter()
            .map(|f| OnHand {
                data_from_plugin: Source::new(&f.source),
                run_utc: DateTime::from_timestamp_millis(f.run_ms).map(utc),
                age_h: age_h(now_ms, f.run_ms),
            })
            .collect(),
        route_note,
        source: if now.run >= COPY_RUNS {
            FROM_COPY
        } else {
            FROM_OPEN
        },
        read_utc: at.to_rfc3339_opts(SecondsFormat::Secs, true),
        note: NAVIGATION,
    })
}

fn result_of(ctx: &Ctx, run: u64) -> Result<(RunNow, Option<DateTime<Utc>>), ToolError> {
    match either(ctx, Ask::PluginResult { run })? {
        (Told::Run(now), taken) => Ok((now, taken)),
        _ => Err(ToolError::NotReady(super::NO_ANSWER.into())),
    }
}

/// Wait for a run that just started, asking twice a second. A run that goes
/// on is told by its number.
fn wait_for(ctx: &Ctx, d: &Dhruva, mut now: RunNow, copy: bool) -> Result<RunNow, ToolError> {
    let until = (Instant::now() + RUN_WAIT).min(d.until - MARGIN);
    while now.running && Instant::now() + POLL < until {
        thread::sleep(POLL);
        // The copy is not taken again for this: the run is in it.
        now = if copy {
            copy_result(ctx, d, now.run)?
        } else {
            match ask(d, &Ask::PluginResult { run: now.run }) {
                Reached::Told(Told::Run(next)) => next,
                Reached::No(why @ (No::Refused(_) | No::Plugin(_))) => return Err(no(why)),
                Reached::Closed => return Err(ToolError::NotReady(CLOSED.to_string())),
                // Not told this time: the number still serves.
                _ => now,
            }
        };
    }
    Ok(now)
}

pub fn plugin_run(ctx: &Ctx, args: PluginRunArgs) -> Result<Answer, ToolError> {
    // What the tool is, first: a download is only ever a draft.
    let what = Ask::PluginTool {
        plugin: args.plugin.clone(),
        tool: args.tool.clone(),
    };
    let (Told::PluginTool(tool), taken) = either(ctx, what)? else {
        return Err(ToolError::NotReady(super::NO_ANSWER.into()));
    };
    let arguments = Value::Object(args.args);
    if tool.needs_yes {
        if taken.is_some() {
            return Err(refused(MUST_OPEN_DOWNLOAD));
        }
        let download = Proposal::PluginRun {
            plugin: args.plugin,
            tool: args.tool,
            args: arguments,
        };
        return propose(ctx, download, args.note.as_deref());
    }
    let what = Ask::PluginRun {
        plugin: args.plugin,
        tool: args.tool,
        args: arguments,
    };
    let (Told::Run(now), taken) = either(ctx, what)? else {
        return Err(ToolError::NotReady(super::NO_ANSWER.into()));
    };
    let Some(d) = &ctx.dhruva else {
        return Err(ToolError::NotReady(CLOSED.into()));
    };
    let now = wait_for(ctx, d, now, taken.is_some())?;
    run_answer(ctx, now, taken)
}

pub fn plugin_result(ctx: &Ctx, args: PluginResultArgs) -> Result<Answer, ToolError> {
    let (now, taken) = result_of(ctx, args.run)?;
    run_answer(ctx, now, taken)
}
