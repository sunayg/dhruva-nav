// SPDX-License-Identifier: GPL-3.0-or-later

//! The tools of Dhruva's plugins: `plugin_tools`, `plugin_run` and
//! `plugin_result`. An open Dhruva answers; with Dhruva closed the server's
//! own copy of the plugins does, and the same way. A download is only ever a
//! draft that a person says yes to in Dhruva.
//!
//! Everything a plugin wrote goes out under `data_from_plugin`.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use dhruva_engine::Engine;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use super::live::{CLOSED, Source, ask, how_long, told};
use super::propose::{MUST_OPEN_DOWNLOAD, propose};
use super::{Answer, Ctx, Dhruva, NAVIGATION, ToolError, clean, round, text, utc};
use crate::drafts_box::Proposal;
use crate::engine_side::{
    May, not_run, plugin_list, run_now, started, switched, tool_now, usable, weather,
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
/// Runs of the copy remembered; the engine keeps fewer results.
const RUNS_KEPT: usize = 64;
const DAY_S: i64 = 24 * 3600;
/// How far ahead of the clock a forecast's time may be.
const AHEAD_S: i64 = 60;

const NO_TOOLS: &str = "No plugin offers tools to AI apps. A plugin may need an update.";
const PREPARING: &str = "Still preparing the plugins. Ask again in a minute.";
const NOT_COPIED: &str = "The plugins can't be copied.";
const CANT_RUN: &str = "The plugins can't run while Dhruva is closed.";
/// Said for a run of the copy while Dhruva is open.
const OPENED: &str = "Dhruva has opened. Ask again.";
pub(super) const INCOMPLETE: &str = "The list of forecasts may not be complete.";
const OLD: &str = "This forecast is old. Get a new one in Dhruva before you rely on it.";
const CLOCK: &str = "This computer's clock may be wrong: a forecast is dated later than now.";
const ENDED: &str = "These forecasts end before now.";
const ON_HAND: &str = "Forecasts on hand. Dhruva can't tell which one the plugin used \
     unless its answer says so.";
const NOT_CHECKED: &str = "Not checked by Dhruva. Use check_route or propose_route.";
const ASK_RESULT: &str = "Ask plugin_result with this run number.";
const FROM_OPEN: &str = "A plugin in Dhruva, open on this computer.";
const FROM_COPY: &str = "A plugin running in Dhruva's MCP server, on a copy.";

/// The runs started in the server's copy of the plugins: the number told to
/// the app, the app and the plugin.
#[derive(Debug, Default)]
pub struct ClosedRuns(Mutex<BTreeMap<u64, (Uuid, String)>>);

impl ClosedRuns {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, (Uuid, String)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
            said.push(OLD.to_string());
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

/// Whether an answer holds places, which may be a route.
fn has_places(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.iter().any(has_places),
        Value::Object(o) => o.iter().any(|(k, v)| {
            let k = k.to_ascii_lowercase();
            k.starts_with("lat") || k.contains("route") || k == "coordinates" || has_places(v)
        }),
        _ => false,
    }
}

/// The answer to a call that a plugin refused, in its words.
pub(crate) fn plugin_refusal(why: &str) -> String {
    json!({
        "refused": PLUGIN_REFUSED,
        "data_from_plugin": { "why": clean(why) },
    })
    .to_string()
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
            let run = COPY_RUNS + run;
            {
                let mut runs = d.runs.lock();
                if runs.len() >= RUNS_KEPT {
                    runs.pop_first();
                }
                runs.insert(run, (app, plugin.clone()));
            }
            // Taken away while the run was being started.
            if let Err(e) = may_use_copy(ctx, d, &plugin) {
                cancel_runs(ctx, d);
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

fn cancel_runs(ctx: &Ctx, d: &Dhruva) {
    let app = d.app.id;
    let _ = ctx.reader.with_plugins(|e| e.assist_cancel(app));
    d.runs.lock().retain(|_, (of, _)| *of != app);
}

/// How a run of the copy stands.
fn copy_result(ctx: &Ctx, d: &Dhruva, run: u64) -> Result<RunNow, ToolError> {
    let app = d.app.id;
    let plugin = match d.runs.lock().get(&run) {
        Some((of, plugin)) if *of == app => plugin.clone(),
        _ => return Err(refused(NO_SUCH_RUN)),
    };
    let (state, forecasts) = on_copy(ctx, |e| {
        (e.assist_state(app, run - COPY_RUNS), e.forecasts_on_hand())
    })?;
    // After reading, so that nothing read is told once it is taken away.
    let facts = on_copy(ctx, Engine::assist_plugins)?;
    let running = match switched(&grant_now(d)?, &plugin, &facts) {
        May::Yes(_) => true,
        May::NotRunning => false,
        May::No => {
            cancel_runs(ctx, d);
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
    message: Option<&'static str>,
    data_from_plugin: Value,
    note: &'static str,
}

fn tool_value(t: &ToolNow) -> Value {
    let mut tool = json!({
        "name": clean(&t.name),
        "description": clean(&t.description),
        "a_person_is_asked": t.needs_yes,
    });
    if let Some(schema) = &t.input_schema {
        tool["args_schema"] = cleaned(schema);
    }
    tool
}

pub fn plugin_tools(ctx: &Ctx, args: PluginToolsArgs) -> Result<Answer, ToolError> {
    let (Told::Plugins(list), taken) = either(ctx, Ask::Plugins)? else {
        return Err(ToolError::NotReady(super::NO_ANSWER.into()));
    };
    let summary = taken.map(closed_line);
    let listed = |message, data_from_plugin| {
        text(&Listed {
            summary: summary.clone(),
            message,
            data_from_plugin,
            note: NAVIGATION,
        })
    };
    let Some(wanted) = args.plugin else {
        let switched = ctx
            .dhruva
            .as_ref()
            .is_some_and(|d| !d.app.plugins.is_empty());
        let empty = list.plugins.is_empty() && list.left_out.is_empty();
        let message = empty.then_some(if switched { NO_TOOLS } else { NOT_SWITCHED_ON });
        let plugins: Vec<Value> = list
            .plugins
            .iter()
            .map(|p| {
                let tools: Vec<Value> = p.tools.iter().map(tool_value).collect();
                json!({ "id": clean(&p.id), "name": clean(&p.name), "tools": tools })
            })
            .collect();
        let left_out: Vec<String> = list.left_out.iter().map(|n| clean(n)).collect();
        let mut data = json!({ "plugins": plugins });
        if !left_out.is_empty() {
            data["not_listed_for_room"] = json!(left_out);
        }
        return listed(message, data);
    };
    // One plugin's tools, each with its schema.
    let schema = |tool: &str| {
        let what = Ask::PluginTool {
            plugin: wanted.clone(),
            tool: tool.to_string(),
        };
        match either(ctx, what)? {
            (Told::PluginTool(t), _) => Ok(t),
            _ => Err(ToolError::NotReady(super::NO_ANSWER.into())),
        }
    };
    let Some(plugin) = list.plugins.iter().find(|p| p.id == wanted) else {
        // Ask for no tool: the answer says why the plugin is not listed.
        schema("")?;
        return listed(Some(NO_TOOLS), json!({ "plugins": [] }));
    };
    let mut tools = Vec::new();
    for t in &plugin.tools {
        tools.push(tool_value(&schema(&t.name)?));
    }
    listed(
        None,
        json!({ "plugins": [{ "id": clean(&plugin.id), "name": clean(&plugin.name), "tools": tools }] }),
    )
}

#[derive(Serialize)]
struct OnHand {
    data_from_plugin: Source,
    run_utc: Option<String>,
    age_h: f64,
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
    let mut summary: Vec<String> = taken.map(closed_line).into_iter().collect();
    summary.extend(freshness(now_ms, &runs, last));
    // Only the copy may have stopped putting its forecasts back.
    if now.run >= COPY_RUNS && ctx.reader.forecasts_incomplete() {
        summary.push(INCOMPLETE.to_string());
    }
    let mut data = Map::new();
    let route_note = now.answer.as_ref().filter(|a| has_places(a));
    let route_note = route_note.map(|_| NOT_CHECKED);
    let state = if now.running {
        if !now.text.is_empty() {
            data.insert("progress".into(), Value::String(clean(&now.text)));
        }
        "running"
    } else if let Some(why) = &now.failed {
        data.insert("error".into(), Value::String(clean(why)));
        "failed"
    } else {
        if let Some(answer) = &now.answer {
            data.insert("answer".into(), cleaned(answer));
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
                age_h: round(now_ms.saturating_sub(f.run_ms) as f64 / 3_600_000.0, 1),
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
