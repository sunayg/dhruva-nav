// SPDX-License-Identifier: GPL-3.0-or-later

//! The drafts queue (plugin design §9.5, plan Task 12).
//!
//! A plugin or an AI app cannot change the route, the marks or the alarms.
//! It can only *propose*: the proposal waits here as a draft until a person
//! taps Approve. Then the engine makes the same call a tap would
//! (`save_route`, `save_waypoint`, `save_track`, `activate_route`).
//!
//! - A draft never changes once made. It carries a hash of what the app shows
//!   (the data, the engine's summary, the note and the source name); approve
//!   with another hash is refused, and the hash is checked again first.
//! - The summary is written here, from the data. Whatever text the plugin
//!   adds is the `note`, plain text of at most 300 characters, shown quoted.
//! - Ids are the engine's. A plugin cannot choose the id of a route, a mark
//!   or a track, so approving can never overwrite one that exists.
//! - At most 20 drafts per source, 24 hours each, kept in memory only, and
//!   at most 4 MiB of them (estimated) per source: see [`MAX_BYTES_PER_SOURCE`].
//! - An AI app ([`Engine::add_ai_draft`]) may also propose to follow a saved
//!   route. That draft lasts 15 minutes and goes when the route is edited or
//!   deleted, or any route starts. Approving it never replaces a followed
//!   route and is refused during a MOB. There is no draft for the anchor
//!   watch or a MOB.
//! - An AI app can also ask for a plugin's download ([`DraftData::PluginRun`]).
//!   The draft lasts 15 minutes; approving it starts the plugin's tool as the
//!   person's own job.
//! - The engine checks an AI's routes against the charts itself
//!   ([`Engine::check_ai_draft`]). The hash covers what it found, so a yes to
//!   an older answer is refused. A finding warns; the person decides.
//!
//! The queue has its own small lock, a leaf: it may be taken while the
//! engine's `core` or `data` lock is held, and nothing is taken while it is
//! held. `core` waits for it, so no draft is hashed under it. A proposal never
//! takes `core`, but for one to follow a route, which reads one snapshot. The
//! chart check never takes it.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use dhruva_core::{LatLon, distance_nm};
use dhruva_plugin_protocol::{
    ChartOptions, ChartSegment, DraftProposal, HostError, MAX_ASSIST_ARGS_BYTES,
    MAX_CHECK_SEGMENTS, MAX_FEATURE_POINTS, MAX_LABEL_CHARS, MAX_MARKS_IN_BOX,
    MAX_POINT_NOTE_CHARS, ProposedData, check_ask_line, check_eta_ms,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::engine::{ChartCheckKey, Clock, Engine, EngineEvent, InstallPause};
use crate::error::EngineError;
use crate::mob::MobState;
use crate::model::{Route, Track, TrackPoint, Waypoint};
use crate::plugins::PluginEvent;
use crate::plugins::assist::AssistRefused;
use crate::plugins::notices::cut_chars;
use crate::plugins::services::strip_text;
use crate::route_check::{Asked, all_clear, findings_and_gaps, folders_missing};

/// Most drafts waiting from one source.
pub const MAX_PER_SOURCE: usize = 20;
/// Most memory the drafts of one source may hold, estimated (see
/// [`estimated_bytes`]). One proposal arrives in one request of under 2 MiB,
/// but the engine expands each point into a `Waypoint` of some 140 bytes plus
/// its strings. The longest proposal there can be is 10,000 points: about
/// 1.5 MB with no text and about 3.1 MB with a 40-character name and a
/// 120-character note on every point (a unit test holds that to the budget).
/// 4 MiB lets any one proposal in, and a few small ones beside it; more would
/// let one plugin hold a large share of the memory of the process that keeps
/// the anchor alarm.
pub const MAX_BYTES_PER_SOURCE: usize = 4 << 20;
/// How long a draft waits.
pub const LIFETIME_MS: i64 = 24 * 3600 * 1000;
/// How long an AI's draft to follow a route waits.
pub const FOLLOW_LIFETIME_MS: i64 = 15 * 60 * 1000;
/// An AI's draft dated further ahead of the clock than this has expired.
const MAX_AHEAD_MS: i64 = 60 * 1000;
/// Most ends of AI drafts kept until they are taken.
const MAX_ENDS: usize = 500;
/// Legs checked in one call, so a long route does not run into the time
/// limit of a call, and a close waits for few of them.
const CHECK_CHUNK: usize = 10;
/// The time the check of one route may take, waits included.
const CHECK_LIMIT: Duration = Duration::from_secs(30);
/// The wait after the chart check answered `Busy`.
const CHECK_RETRY: Duration = Duration::from_millis(100);
/// How long until a route the chart check was too busy for is tried again.
const BUSY_AGAIN_MS: i64 = 60 * 1000;
/// Leg numbers named in a warning, and in the full note.
const WARNING_LEGS: usize = 3;
const NOTE_LEGS: usize = 10;
/// Longest note, in characters.
pub const MAX_NOTE_CHARS: usize = 300;
/// Most points in a proposed route or track.
pub const MAX_POINTS: usize = MAX_FEATURE_POINTS;
/// Most marks in one proposal.
pub const MAX_MARKS: usize = MAX_MARKS_IN_BOX;

type Result<T> = std::result::Result<T, EngineError>;

/// Who made a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftSource {
    /// A plugin id.
    Plugin(String),
    /// An AI app: its id in the list of connected apps.
    Ai(Uuid),
}

impl DraftSource {
    /// The plugin that made it, if it was one.
    pub fn plugin(&self) -> Option<&str> {
        match self {
            DraftSource::Plugin(id) => Some(id),
            DraftSource::Ai(_) => None,
        }
    }

    /// The AI app that made it, if it was one.
    pub fn ai(&self) -> Option<Uuid> {
        match self {
            DraftSource::Plugin(_) => None,
            DraftSource::Ai(app) => Some(*app),
        }
    }
}

/// What a draft would do. There is none for the anchor watch or a MOB.
#[derive(Debug, Clone, PartialEq)]
pub enum DraftData {
    NewRoute(Route),
    NewMarks(Vec<Waypoint>),
    NewTrack(Track),
    /// Follow this saved route, as it was when it was proposed.
    StartRoute(Route),
    /// Run a plugin's tool that uses the internet.
    PluginRun {
        /// The plugin's id.
        plugin: String,
        /// Its name, as shown.
        name: String,
        tool: String,
        /// A JSON object.
        args: String,
        /// The plugin's line about what it will fetch.
        asks: String,
        /// The sites its manifest names.
        hosts: Vec<String>,
        /// The SHA-256 of the plugin's component: the yes is for this one.
        file: [u8; 32],
    },
}

/// What the engine's own chart check found on an AI's route.
#[derive(Debug, Clone, PartialEq)]
pub enum DraftCheck {
    NotYet,
    Done {
        /// The worst finding, naming few legs. `None`: nothing was found.
        worst: Option<String>,
        /// Every finding, worst first.
        findings: Vec<String>,
        /// The person's safety depth, which was checked for.
        min_depth_m: f64,
    },
    /// Why it could not be checked, to show as it is.
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub id: Uuid,
    pub source: DraftSource,
    /// The plugin's name as shown (plain text).
    pub source_name: String,
    pub data: DraftData,
    /// Plugin text, at most 300 characters, shown quoted.
    pub note: Option<String>,
    /// Written by the engine from `data`.
    pub summary: String,
    pub created_ms: i64,
    /// `Some` for an AI's route and follow drafts.
    pub check: Option<DraftCheck>,
    /// Covers the data, summary, note, source name and check.
    pub hash: [u8; 32],
}

/// What a draft holds in memory, estimated: its points as they are stored
/// (the struct and its strings) and its text. An estimate, not an
/// allocator count; it is the same each time, so a budget built on it is
/// exact in its own terms.
pub fn estimated_bytes(data: &DraftData, note: Option<&str>, summary: &str) -> usize {
    let text = |s: &Option<String>| s.as_ref().map_or(0, String::len);
    let waypoint =
        |w: &Waypoint| size_of::<Waypoint>() + w.name.len() + text(&w.sym) + text(&w.note);
    let body = match data {
        DraftData::NewRoute(r) | DraftData::StartRoute(r) => {
            size_of::<Route>() + r.name.len() + r.points.iter().map(waypoint).sum::<usize>()
        }
        DraftData::NewMarks(m) => m.iter().map(waypoint).sum(),
        DraftData::NewTrack(t) => {
            size_of::<Track>() + t.name.len() + t.points.len() * size_of::<TrackPoint>()
        }
        DraftData::PluginRun {
            plugin,
            name,
            tool,
            args,
            asks,
            hosts,
            ..
        } => {
            let hosts: usize = hosts.iter().map(String::len).sum();
            plugin.len() + name.len() + tool.len() + args.len() + asks.len() + hosts
        }
    };
    size_of::<Draft>() + body + note.map_or(0, str::len) + summary.len()
}

/// What a draft is, without its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftKind {
    Route,
    Marks,
    Track,
    /// Follow a saved route.
    StartRoute,
    /// A plugin's download.
    PluginRun,
}

/// A draft as the app lists it: everything but its points, which are many
/// (up to 10,000) and are asked for one draft at a time ([`Engine::draft`]).
#[derive(Debug, Clone, PartialEq)]
pub struct DraftSummary {
    pub id: Uuid,
    pub source: DraftSource,
    pub source_name: String,
    pub kind: DraftKind,
    /// The route's or track's name, or the plugin's; none for marks.
    pub name: Option<String>,
    /// The id of the plugin a [`DraftKind::PluginRun`] would run.
    pub run_plugin: Option<String>,
    pub point_count: usize,
    pub summary: String,
    pub note: Option<String>,
    pub created_ms: i64,
    /// `Some` for an AI's route and follow drafts.
    pub check: Option<DraftCheck>,
    pub hash: [u8; 32],
}

const CHECK_FAILED: &str = "The route could not be checked.";
const CHECK_BUSY: &str = "The route could not be checked now.";
const FOLLOW_WAY: &str = "The way from the boat to the first point is not checked.";

impl DraftSummary {
    /// The one line that must be seen before Approve. `None`: nothing to warn
    /// about.
    pub fn warning(&self) -> Option<String> {
        match self.check.as_ref()? {
            DraftCheck::NotYet => Some("Not checked yet.".into()),
            DraftCheck::Failed(why) => Some(why.clone()),
            DraftCheck::Done { worst: Some(w), .. } => Some(w.clone()),
            DraftCheck::Done { worst: None, .. } => {
                (self.kind == DraftKind::StartRoute).then(|| FOLLOW_WAY.into())
            }
        }
    }

    /// Everything the check has to say. A draft to follow a route always
    /// says that the way to its first point was not checked.
    pub fn check_note(&self) -> Option<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut depths = false;
        if let DraftCheck::Done {
            findings,
            min_depth_m,
            ..
        } = self.check.as_ref()?
        {
            // A route of one point has no leg to call clear.
            depths = self.point_count > 1;
            lines.extend(findings.iter().cloned());
            if findings.is_empty() && depths {
                lines.push(all_clear(asked(*min_depth_m)));
            }
        }
        if self.kind == DraftKind::StartRoute {
            lines.push(FOLLOW_WAY.into());
        }
        if depths {
            lines.push("Chart depths. The tide is not added.".into());
        }
        (!lines.is_empty()).then(|| lines.join(" "))
    }
}

/// A draft is checked for the person's safety depth and no clearance.
fn asked(min_depth_m: f64) -> Asked {
    Asked {
        min_depth_m,
        clearance_m: 0.0,
    }
}

impl From<&Draft> for DraftSummary {
    fn from(d: &Draft) -> Self {
        let (kind, name, point_count) = match &d.data {
            DraftData::NewRoute(r) => (DraftKind::Route, Some(r.name.clone()), r.points.len()),
            DraftData::NewMarks(m) => (DraftKind::Marks, None, m.len()),
            DraftData::NewTrack(t) => (DraftKind::Track, Some(t.name.clone()), t.points.len()),
            // A saved route's name is as it was typed or imported.
            DraftData::StartRoute(r) => (
                DraftKind::StartRoute,
                Some(clean_name(&r.name, "Route")),
                r.points.len(),
            ),
            DraftData::PluginRun { name, .. } => (DraftKind::PluginRun, Some(name.clone()), 0),
        };
        DraftSummary {
            id: d.id,
            source: d.source.clone(),
            source_name: d.source_name.clone(),
            kind,
            name,
            run_plugin: match &d.data {
                DraftData::PluginRun { plugin, .. } => Some(plugin.clone()),
                _ => None,
            },
            point_count,
            summary: d.summary.clone(),
            note: d.note.clone(),
            created_ms: d.created_ms,
            check: d.check.clone(),
            hash: d.hash,
        }
    }
}

/// A proposal from an AI app, read from its file: nothing in it is trusted.
#[derive(Debug, Clone, PartialEq)]
pub struct AiDraft {
    /// Made with the file, so the app can ask about it.
    pub id: Uuid,
    /// The app's id in the list of connected apps.
    pub app: Uuid,
    pub app_name: String,
    pub made: DateTime<Utc>,
    pub what: AiDraftData,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AiDraftData {
    New(ProposedData),
    /// Follow the saved route with this id.
    StartRoute(Uuid),
    /// Run a plugin's tool that uses the internet. `asks` is the line the
    /// plugin gave for `args`.
    PluginRun {
        plugin: String,
        tool: String,
        args: String,
        asks: String,
    },
}

/// [`AiDraftRefused::Bad`] texts for a draft that is not at fault: it waits.
pub const ALREADY_KNOWN: &str = "this draft is already known";
pub const TOO_LARGE: &str = "the draft is too large";

/// Why an AI's draft was not queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiDraftRefused {
    /// The app already has 20 waiting.
    TooMany,
    Expired,
    /// A route is being followed: an AI never replaces it.
    Following,
    /// A MOB is active.
    Mob,
    NoSuchRoute,
    /// The saved routes or the alarm state cannot be read yet.
    NotReady,
    Bad(String),
    /// The plugin can't be asked for this now.
    Plugin(String),
}

/// How an AI's draft ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftEnd {
    Approved,
    Dismissed,
    Expired,
    /// The route to follow was edited or deleted.
    RouteChanged,
    /// Another route was started.
    RouteStarted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiDraftEnd {
    pub draft: Uuid,
    pub app: Uuid,
    pub end: DraftEnd,
    /// The ids of the route or marks that were saved.
    pub saved: Vec<Uuid>,
}

/// Why an approved download did not start, to show as it is.
fn not_started(why: AssistRefused) -> String {
    match why {
        AssistRefused::InternetOff => "Turn on \"Plugins may use the internet\" first.".into(),
        AssistRefused::Busy => "That plugin is busy. Try again in a moment.".into(),
        AssistRefused::NotRunning => "That plugin is not running.".into(),
        AssistRefused::Blocked => {
            "That plugin broke on an AI app's question. Restart Dhruva first.".into()
        }
        AssistRefused::NoSuchTool | AssistRefused::NeedsYes => {
            "That plugin no longer offers this.".into()
        }
        AssistRefused::Bad(why) | AssistRefused::Plugin(why) => why,
        AssistRefused::Person => "That plugin is busy. Try again in a moment.".into(),
        AssistRefused::TooLate => "The plugin did not answer in time.".into(),
        AssistRefused::Stopped => "That plugin stopped.".into(),
        AssistRefused::Broke => "That plugin broke.".into(),
    }
}

// ------------------------------------------------------------ building

fn core_pos(p: &dhruva_plugin_protocol::LatLon) -> std::result::Result<LatLon, String> {
    if !p.lat_deg.is_finite() || !p.lon_deg.is_finite() {
        return Err("a position is not a finite number".into());
    }
    if p.lat_deg.abs() > 90.0 || p.lon_deg.abs() > 180.0 {
        return Err("a position is off the globe".into());
    }
    Ok(LatLon {
        lat: p.lat_deg,
        lon: p.lon_deg,
    })
}

/// Longest name in a summary, in characters.
pub const MAX_SUMMARY_NAME_CHARS: usize = 40;

/// Quote marks made plain apostrophes: a name or a note shown in quotes must
/// not close them.
fn plain_quotes(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(
                c,
                '"' | '\u{201C}'
                    | '\u{201D}'
                    | '\u{201E}'
                    | '\u{201F}'
                    | '\u{2033}'
                    | '\u{FF02}'
                    | '\u{301E}'
                    | '\u{301F}'
                    | '\u{3003}'
            ) {
                '\''
            } else {
                c
            }
        })
        .collect()
}

/// A name as it is shown: plain text, no quote marks (they would let a name
/// close the summary's own quotes), whitespace runs made one space, at most
/// 200 characters, or `fallback`.
fn clean_name(s: &str, fallback: &str) -> String {
    let plain = plain_quotes(&strip_text(s));
    let one_line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = cut_chars(&one_line, MAX_LABEL_CHARS);
    if n.trim().is_empty() {
        fallback.to_string()
    } else {
        n
    }
}

/// The name as the summary shows it: at most 40 characters, so the facts
/// after it (legs, length) are always on screen.
fn summary_name(s: &str) -> String {
    let name = clean_name(s, "Route");
    cut_chars(&name, MAX_SUMMARY_NAME_CHARS)
        .trim_end()
        .to_string()
}

fn clean_note(s: &Option<String>) -> Option<String> {
    clean_text_to(s.as_deref()?, MAX_NOTE_CHARS)
}

/// A note on one route point: cleaned as the draft's note is, cut at
/// [`MAX_POINT_NOTE_CHARS`].
fn clean_point_note(s: &Option<String>) -> Option<String> {
    clean_text_to(s.as_deref()?, MAX_POINT_NOTE_CHARS)
}

fn clean_text_to(s: &str, max: usize) -> Option<String> {
    let n = cut_chars(&plain_quotes(&strip_text(s)), max);
    if n.trim().is_empty() { None } else { Some(n) }
}

fn path_nm(points: impl IntoIterator<Item = LatLon>) -> f64 {
    let mut total = 0.0;
    let mut prev: Option<LatLon> = None;
    for p in points {
        if let Some(q) = prev {
            total += distance_nm(q, p);
        }
        prev = Some(p);
    }
    total
}

/// The summary the person reads, from the data alone.
pub fn summarise(data: &DraftData) -> String {
    match data {
        DraftData::NewRoute(r) => format!(
            "New route \"{}\", {} {}, {:.1} nm",
            summary_name(&r.name),
            r.points.len().saturating_sub(1),
            if r.points.len() == 2 { "leg" } else { "legs" },
            path_nm(r.points.iter().map(|p| p.pos))
        ),
        // A "Go to" route has no leg to count.
        DraftData::StartRoute(r) if r.points.len() == 1 => {
            format!("Start following \"{}\", 1 point", summary_name(&r.name))
        }
        DraftData::StartRoute(r) => format!(
            "Start following \"{}\", {} {}, {:.1} nm",
            summary_name(&r.name),
            r.points.len().saturating_sub(1),
            if r.points.len() == 2 { "leg" } else { "legs" },
            path_nm(r.points.iter().map(|p| p.pos))
        ),
        DraftData::NewMarks(m) if m.len() == 1 => "1 new mark".to_string(),
        DraftData::NewMarks(m) => format!("{} new marks", m.len()),
        DraftData::NewTrack(t) => format!(
            "New track \"{}\", {:.1} nm",
            summary_name(&t.name),
            path_nm(t.points.iter().map(|p| p.pos))
        ),
        // The plugin's name comes first, so that its line can't pass for
        // Dhruva's.
        DraftData::PluginRun {
            name, asks, hosts, ..
        } => format!(
            "{name} wants to download: {asks}\nFrom {}",
            hosts.join(", ")
        ),
    }
}

/// Check a draft's data the way it is checked when it is made and again
/// before it is applied.
pub fn check(data: &DraftData) -> std::result::Result<(), String> {
    let pos = |p: &LatLon| {
        if p.lat.is_finite() && p.lon.is_finite() && p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0 {
            Ok(())
        } else {
            Err("a position is off the globe".to_string())
        }
    };
    match data {
        DraftData::NewRoute(r) => {
            if r.points.len() < 2 {
                return Err("a route needs at least 2 points".into());
            }
            if r.points.len() > MAX_POINTS {
                return Err(format!("a route may have at most {MAX_POINTS} points"));
            }
            r.points.iter().try_for_each(|p| {
                pos(&p.pos)?;
                match p.eta {
                    Some(t) => check_eta_ms(t.timestamp_millis(), "a route point time"),
                    None => Ok(()),
                }
            })
        }
        DraftData::NewMarks(m) => {
            if m.is_empty() {
                return Err("no marks were proposed".into());
            }
            if m.len() > MAX_MARKS {
                return Err(format!("at most {MAX_MARKS} marks in one draft"));
            }
            m.iter().try_for_each(|w| pos(&w.pos))
        }
        DraftData::NewTrack(t) => {
            if t.points.len() < 2 {
                return Err("a track needs at least 2 points".into());
            }
            if t.points.len() > MAX_POINTS {
                return Err(format!("a track may have at most {MAX_POINTS} points"));
            }
            t.points.iter().try_for_each(|p| pos(&p.pos))?;
            crate::store::check_track_times(t)
        }
        DraftData::StartRoute(r) => {
            if r.points.is_empty() {
                return Err("the route has no points".into());
            }
            r.points.iter().try_for_each(|p| pos(&p.pos))
        }
        DraftData::PluginRun {
            args, asks, hosts, ..
        } => {
            if args.len() > MAX_ASSIST_ARGS_BYTES {
                return Err("the question is over 8 KiB".into());
            }
            if hosts.is_empty() {
                return Err("the plugin names no site".into());
            }
            check_ask_line(asks)
        }
    }
}

/// Turn a plugin's proposal into engine data: plain-text names, positions
/// checked, engine-made ids. A bad proposal is an error text for the plugin.
pub(crate) fn build(
    p: &DraftProposal,
    now: DateTime<Utc>,
) -> std::result::Result<(DraftData, Option<String>), String> {
    let data = match &p.data {
        ProposedData::NewRoute(r) => {
            if r.points.len() > MAX_POINTS {
                return Err(format!("a route may have at most {MAX_POINTS} points"));
            }
            let mut points = Vec::with_capacity(r.points.len());
            for (i, q) in r.points.iter().enumerate() {
                points.push(Waypoint {
                    id: Uuid::new_v4(),
                    name: format!("{:03}", i + 1),
                    pos: core_pos(q)?,
                    sym: None,
                    note: None,
                    created: None,
                    eta: None,
                });
            }
            DraftData::NewRoute(Route {
                id: Uuid::new_v4(),
                name: clean_name(&r.name, "Route"),
                points,
            })
        }
        ProposedData::NewNamedRoute(r) => {
            if r.points.len() > MAX_POINTS {
                return Err(format!("a route may have at most {MAX_POINTS} points"));
            }
            let mut points = Vec::with_capacity(r.points.len());
            for (i, q) in r.points.iter().enumerate() {
                let number = format!("{:03}", i + 1);
                points.push(Waypoint {
                    id: Uuid::new_v4(),
                    name: match &q.name {
                        Some(n) => clean_name(n, &number),
                        None => number,
                    },
                    pos: core_pos(&q.at)?,
                    sym: None,
                    note: clean_point_note(&q.note),
                    created: None,
                    eta: match q.eta_ms {
                        Some(ms) => Some(
                            DateTime::from_timestamp_millis(ms)
                                .ok_or("a route point time is out of range")?,
                        ),
                        None => None,
                    },
                });
            }
            DraftData::NewRoute(Route {
                id: Uuid::new_v4(),
                name: clean_name(&r.name, "Route"),
                points,
            })
        }
        ProposedData::NewMarks(m) => {
            if m.len() > MAX_MARKS {
                return Err(format!("at most {MAX_MARKS} marks in one draft"));
            }
            let mut out = Vec::with_capacity(m.len());
            for w in m {
                // The plugin's id (empty in a proposal) is not used.
                out.push(Waypoint {
                    id: Uuid::new_v4(),
                    name: clean_name(&w.name, "Mark"),
                    pos: core_pos(&w.at)?,
                    sym: None,
                    note: None,
                    created: Some(now),
                    eta: None,
                });
            }
            DraftData::NewMarks(out)
        }
        ProposedData::NewTrack(t) => {
            if t.points.len() > MAX_POINTS {
                return Err(format!("a track may have at most {MAX_POINTS} points"));
            }
            let mut points = Vec::with_capacity(t.points.len());
            for (ms, q) in &t.points {
                points.push(TrackPoint {
                    pos: core_pos(q)?,
                    time: Some(
                        DateTime::from_timestamp_millis(*ms)
                            .ok_or("a track time is out of range")?,
                    ),
                    segment: 0,
                });
            }
            DraftData::NewTrack(Track {
                id: Uuid::new_v4(),
                name: clean_name(&t.name, "Track"),
                points,
            })
        }
    };
    check(&data)?;
    Ok((data, clean_note(&p.note)))
}

// ------------------------------------------------------------ the hash

fn put(h: &mut Sha256, bytes: &[u8]) {
    h.update((bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

fn put_pos(h: &mut Sha256, p: LatLon) {
    h.update(p.lat.to_bits().to_le_bytes());
    h.update(p.lon.to_bits().to_le_bytes());
}

fn put_route(h: &mut Sha256, r: &Route) {
    put(h, r.id.as_bytes());
    put(h, r.name.as_bytes());
    h.update((r.points.len() as u64).to_le_bytes());
    r.points.iter().for_each(|w| put_waypoint(h, w));
}

fn put_check(h: &mut Sha256, check: &Option<DraftCheck>) {
    match check {
        None => put(h, b"no check"),
        Some(DraftCheck::NotYet) => put(h, b"not checked yet"),
        Some(DraftCheck::Failed(why)) => {
            put(h, b"check failed");
            put(h, why.as_bytes());
        }
        Some(DraftCheck::Done {
            worst,
            findings,
            min_depth_m,
        }) => {
            put(h, b"checked");
            h.update(min_depth_m.to_bits().to_le_bytes());
            h.update([u8::from(worst.is_some())]);
            put(h, worst.as_deref().unwrap_or("").as_bytes());
            h.update((findings.len() as u64).to_le_bytes());
            findings.iter().for_each(|f| put(h, f.as_bytes()));
        }
    }
}

fn put_waypoint(h: &mut Sha256, w: &Waypoint) {
    put(h, w.id.as_bytes());
    put(h, w.name.as_bytes());
    put_pos(h, w.pos);
    put(h, w.sym.as_deref().unwrap_or("").as_bytes());
    // A note and an ETA of a route point are shown: a missing one and an
    // empty one must not hash alike, so each says whether it is there.
    match &w.note {
        Some(n) => {
            put(h, b"note");
            put(h, n.as_bytes());
        }
        None => put(h, b"no note"),
    }
    h.update(
        w.eta
            .map_or(i64::MIN, |t| t.timestamp_millis())
            .to_le_bytes(),
    );
    h.update(
        w.created
            .map_or(i64::MIN, |t| t.timestamp_millis())
            .to_le_bytes(),
    );
}

/// The hash of what the app shows. Every field is length-prefixed, so one
/// field cannot run into the next.
pub fn hash_of(
    source: &DraftSource,
    source_name: &str,
    data: &DraftData,
    note: &Option<String>,
    summary: &str,
    check: &Option<DraftCheck>,
) -> [u8; 32] {
    let mut h = Sha256::new();
    put(&mut h, b"dhruva-draft-1");
    match source {
        DraftSource::Plugin(id) => {
            put(&mut h, b"plugin");
            put(&mut h, id.as_bytes());
        }
        DraftSource::Ai(app) => {
            put(&mut h, b"ai");
            put(&mut h, app.as_bytes());
        }
    }
    put(&mut h, source_name.as_bytes());
    put(&mut h, summary.as_bytes());
    match note {
        Some(n) => {
            put(&mut h, b"note");
            put(&mut h, n.as_bytes());
        }
        None => put(&mut h, b"no note"),
    }
    match data {
        DraftData::NewRoute(r) => {
            put(&mut h, b"route");
            put_route(&mut h, r);
        }
        DraftData::StartRoute(r) => {
            put(&mut h, b"follow");
            put_route(&mut h, r);
        }
        DraftData::NewMarks(m) => {
            put(&mut h, b"marks");
            h.update((m.len() as u64).to_le_bytes());
            m.iter().for_each(|w| put_waypoint(&mut h, w));
        }
        DraftData::NewTrack(t) => {
            put(&mut h, b"track");
            put(&mut h, t.id.as_bytes());
            put(&mut h, t.name.as_bytes());
            h.update((t.points.len() as u64).to_le_bytes());
            for p in &t.points {
                put_pos(&mut h, p.pos);
                h.update(
                    p.time
                        .map_or(i64::MIN, |t| t.timestamp_millis())
                        .to_le_bytes(),
                );
                h.update(p.segment.to_le_bytes());
            }
        }
        DraftData::PluginRun {
            plugin,
            name,
            tool,
            args,
            asks,
            hosts,
            file,
        } => {
            put(&mut h, b"plugin run");
            h.update(file);
            for text in [plugin, name, tool, args, asks] {
                put(&mut h, text.as_bytes());
            }
            h.update((hosts.len() as u64).to_le_bytes());
            hosts.iter().for_each(|host| put(&mut h, host.as_bytes()));
        }
    }
    put_check(&mut h, check);
    h.finalize().into()
}

impl Draft {
    /// The hash of this draft's contents as they are now.
    pub fn compute_hash(&self) -> [u8; 32] {
        hash_of(
            &self.source,
            &self.source_name,
            &self.data,
            &self.note,
            &self.summary,
            &self.check,
        )
    }
}

// ------------------------------------------------------------ the queue

/// Why a draft was not queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    /// The source already has 20 waiting.
    TooMany,
    /// The source's drafts would hold more than [`MAX_BYTES_PER_SOURCE`].
    TooMuch,
    /// A draft with this id waits, is being applied or has just ended.
    Known,
}

struct Item {
    seq: u64,
    draft: Draft,
    /// [`estimated_bytes`] of the draft, made once.
    bytes: usize,
    age: Age,
    /// What the draft was checked against; `None` until it is checked.
    checked: Option<ChartCheckKey>,
    /// When to check again, after the chart check was too busy.
    retry_ms: Option<i64>,
}

/// How old an AI's draft is. A clock set back must not make it younger, so
/// this goes by the wall clock (which runs on while the computer sleeps) and
/// by a steady one, whichever says more.
struct Age {
    /// The steps forward the wall clock was seen to make, and the age when
    /// it was queued.
    seen_ms: i64,
    last_ms: i64,
    queued: Instant,
    queued_age_ms: i64,
}

impl Age {
    fn new(created_ms: i64, now_ms: i64) -> Age {
        let age = now_ms.saturating_sub(created_ms).max(0);
        Age {
            seen_ms: age,
            last_ms: now_ms,
            queued: Instant::now(),
            queued_age_ms: age,
        }
    }

    fn at(&mut self, created_ms: i64, now_ms: i64) -> i64 {
        let step = now_ms.saturating_sub(self.last_ms).max(0);
        self.seen_ms = self.seen_ms.saturating_add(step);
        self.last_ms = now_ms;
        let steady = i64::try_from(self.queued.elapsed().as_millis()).unwrap_or(i64::MAX);
        self.seen_ms
            .max(now_ms.saturating_sub(created_ms))
            .max(self.queued_age_ms.saturating_add(steady))
    }
}

fn lifetime_ms(data: &DraftData) -> i64 {
    match data {
        DraftData::StartRoute(_) | DraftData::PluginRun { .. } => FOLLOW_LIFETIME_MS,
        _ => LIFETIME_MS,
    }
}

impl Item {
    fn expired(&mut self, now_ms: i64) -> bool {
        let made = self.draft.created_ms;
        if self.draft.source.ai().is_none() {
            return now_ms.saturating_sub(made) >= LIFETIME_MS;
        }
        made.saturating_sub(now_ms) > MAX_AHEAD_MS
            || self.age.at(made, now_ms) >= lifetime_ms(&self.draft.data)
    }
}

/// A draft that is out of the queue.
struct Out {
    id: Uuid,
    /// The route a follow draft is for.
    follow: Option<Uuid>,
    /// Set when it would have been dropped from the queue.
    dropped: Arc<OnceLock<DraftEnd>>,
}

#[derive(Default)]
struct Inner {
    next_seq: u64,
    items: Vec<Item>,
    /// Drafts taken out to be applied, neither back nor finished.
    out: Vec<Out>,
    /// Ends of AI drafts not taken yet, the oldest first.
    ends: VecDeque<AiDraftEnd>,
}

impl Inner {
    /// Every way out of the queue comes through here, whichever thread does
    /// it, so an AI app is told how each of its drafts ended.
    fn ended(&mut self, d: &Draft, end: DraftEnd, saved: Vec<Uuid>) {
        let Some(app) = d.source.ai() else { return };
        if self.ends.len() >= MAX_ENDS {
            self.ends.pop_front();
        }
        self.ends.push_back(AiDraftEnd {
            draft: d.id,
            app,
            end,
            saved,
        });
    }

    /// Whether a draft with this id waits, is being applied, or has ended
    /// and was not told yet: its file may still be there, and must not bring
    /// it back.
    fn known(&self, id: Uuid) -> bool {
        self.items.iter().any(|i| i.draft.id == id)
            || self.out.iter().any(|o| o.id == id)
            || self.ends.iter().any(|e| e.draft == id)
    }

    /// Take out every draft `gone` picks.
    fn take_where(&mut self, mut gone: impl FnMut(&mut Item) -> bool) -> Vec<Draft> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.items.len() {
            if gone(&mut self.items[i]) {
                out.push(self.items.remove(i).draft);
            } else {
                i += 1;
            }
        }
        out
    }
}

/// A draft taken out to be applied: `restore` puts it back, `finish` ends it.
pub(crate) struct Taken(Item, Arc<OnceLock<DraftEnd>>);

impl Taken {
    pub fn draft(&self) -> &Draft {
        &self.0.draft
    }
}

pub struct Drafts {
    clock: Clock,
    /// The queue. A leaf: may be taken under core or data, takes nothing.
    m: Mutex<Inner>,
    /// Test hook: runs in `approve_draft` between taking the draft out and
    /// applying it, with no lock held.
    approve_pause: Mutex<Option<InstallPause>>,
    /// Test hook: runs inside the chart check, with no lock held.
    check_pause: Mutex<Option<InstallPause>>,
    /// Test hook: runs between queueing a follow draft and reading its
    /// route again, with no lock held.
    propose_pause: Mutex<Option<InstallPause>>,
    /// Test hook: the chart check answers `Busy` and has no time left.
    check_busy: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drafts {
    pub fn new(clock: Clock) -> Self {
        Drafts {
            clock,
            m: Mutex::new(Inner::default()),
            approve_pause: Mutex::new(None),
            check_pause: Mutex::new(None),
            propose_pause: Mutex::new(None),
            check_busy: AtomicBool::new(false),
        }
    }

    pub(crate) fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    /// Queue a draft. The engine's summary and hash are made here.
    pub(crate) fn add(
        &self,
        source: DraftSource,
        source_name: String,
        data: DraftData,
        note: Option<String>,
    ) -> std::result::Result<Draft, AddError> {
        let created_ms = self.now().timestamp_millis();
        self.push(Uuid::new_v4(), source, source_name, data, note, created_ms)
    }

    /// `created_ms` is not later than now. An AI's routes start unchecked.
    fn push(
        &self,
        id: Uuid,
        source: DraftSource,
        source_name: String,
        data: DraftData,
        note: Option<String>,
        created_ms: i64,
    ) -> std::result::Result<Draft, AddError> {
        let routed = matches!(data, DraftData::NewRoute(_) | DraftData::StartRoute(_));
        let check = (source.ai().is_some() && routed).then_some(DraftCheck::NotYet);
        let summary = summarise(&data);
        let bytes = estimated_bytes(&data, note.as_deref(), &summary);
        let hash = hash_of(&source, &source_name, &data, &note, &summary, &check);
        let age = Age::new(created_ms, self.now().timestamp_millis());
        let mut g = lock(&self.m);
        if g.known(id) {
            return Err(AddError::Known);
        }
        let (count, held) = g
            .items
            .iter()
            .filter(|i| i.draft.source == source)
            .fold((0, 0usize), |(n, b), i| (n + 1, b.saturating_add(i.bytes)));
        if count >= MAX_PER_SOURCE {
            return Err(AddError::TooMany);
        }
        if held.saturating_add(bytes) > MAX_BYTES_PER_SOURCE {
            return Err(AddError::TooMuch);
        }
        let draft = Draft {
            id,
            source,
            source_name,
            data,
            note,
            summary,
            created_ms,
            check,
            hash,
        };
        g.next_seq += 1;
        let seq = g.next_seq;
        g.items.push(Item {
            seq,
            draft: draft.clone(),
            bytes,
            age,
            checked: None,
            retry_ms: None,
        });
        Ok(draft)
    }

    /// Whether `source` may queue one more (a cheap look before the proposal
    /// is built).
    pub(crate) fn has_room(&self, source: &DraftSource) -> bool {
        lock(&self.m)
            .items
            .iter()
            .filter(|i| i.draft.source == *source)
            .count()
            < MAX_PER_SOURCE
    }

    /// Drafts past their time leave the queue; they are returned so the
    /// plugin can be told.
    pub(crate) fn expire(&self) -> Vec<Draft> {
        let now = self.now().timestamp_millis();
        let mut g = lock(&self.m);
        let gone = g.take_where(|i| i.expired(now));
        for d in &gone {
            g.ended(d, DraftEnd::Expired, Vec::new());
        }
        gone
    }

    /// Drop the drafts to follow route `route`, or any route (`None`). True
    /// if there was one.
    fn drop_follow(&self, route: Option<Uuid>, end: DraftEnd) -> bool {
        let mut g = lock(&self.m);
        let gone = g.take_where(|i| match &i.draft.data {
            DraftData::StartRoute(r) => route.is_none_or(|id| r.id == id),
            _ => false,
        });
        for d in &gone {
            g.ended(d, end, Vec::new());
        }
        for o in &g.out {
            if o.follow.is_some_and(|f| route.is_none_or(|id| f == id)) {
                // The first reason stands.
                let _ = o.dropped.set(end);
            }
        }
        !gone.is_empty()
    }

    /// Mark the drafts not checked against `now` as not checked. True if
    /// there was one.
    fn stale(&self, now: ChartCheckKey) -> bool {
        let old: Vec<Draft> = lock(&self.m)
            .items
            .iter()
            .filter(|i| i.checked.is_some_and(|c| c != now))
            .map(|i| i.draft.clone())
            .collect();
        let mut any = false;
        for d in old {
            any |= self.put_check_on(d, DraftCheck::NotYet, None, None);
        }
        any
    }

    /// The oldest draft to check, and its points. New ones come before
    /// those the check was too busy for.
    fn next_unchecked(&self) -> Option<(Uuid, Vec<LatLon>)> {
        let now = self.now().timestamp_millis();
        // A clock set back does not put a retry off.
        let due = |at: i64| now >= at || at.saturating_sub(now) > BUSY_AGAIN_MS;
        let points = |i: &Item| match &i.draft.data {
            DraftData::NewRoute(r) | DraftData::StartRoute(r) => Some((
                i.draft.id,
                r.points.iter().map(|p| p.pos).collect::<Vec<_>>(),
            )),
            _ => None,
        };
        let g = lock(&self.m);
        let new = g
            .items
            .iter()
            .filter(|i| i.draft.check == Some(DraftCheck::NotYet))
            .find_map(points);
        new.or_else(|| {
            g.items
                .iter()
                .filter(|i| i.retry_ms.is_some_and(due))
                .find_map(points)
        })
    }

    /// False if the draft has gone.
    fn set_check(&self, id: Uuid, check: DraftCheck, against: ChartCheckKey) -> bool {
        let busy = matches!(&check, DraftCheck::Failed(why) if why == CHECK_BUSY);
        let retry_ms = busy.then(|| self.now().timestamp_millis() + BUSY_AGAIN_MS);
        let Some(draft) = self.get(id) else {
            return false;
        };
        self.put_check_on(draft, check, Some(against), retry_ms)
    }

    /// Give the queued draft that is still `draft` this check. The hash is
    /// made with no lock held. False if it has gone or changed meanwhile.
    fn put_check_on(
        &self,
        mut draft: Draft,
        check: DraftCheck,
        against: Option<ChartCheckKey>,
        retry_ms: Option<i64>,
    ) -> bool {
        let was = draft.hash;
        draft.check = Some(check);
        let hash = draft.compute_hash();
        let mut g = lock(&self.m);
        let Some(i) = g
            .items
            .iter_mut()
            .find(|i| i.draft.id == draft.id && i.draft.hash == was)
        else {
            return false;
        };
        i.draft.check = draft.check;
        i.draft.hash = hash;
        i.checked = against;
        i.retry_ms = retry_ms;
        true
    }

    /// Whether a queued draft is one the charts are checked for.
    fn has_checks(&self) -> bool {
        lock(&self.m).items.iter().any(|i| i.draft.check.is_some())
    }

    /// Every draft, newest first.
    pub fn list(&self) -> Vec<Draft> {
        let g = lock(&self.m);
        g.items.iter().rev().map(|i| i.draft.clone()).collect()
    }

    /// Every draft as a summary, newest first. Copies no points.
    pub fn summaries(&self) -> Vec<DraftSummary> {
        let g = lock(&self.m);
        g.items.iter().rev().map(|i| (&i.draft).into()).collect()
    }

    /// One draft, with its points.
    pub fn get(&self, id: Uuid) -> Option<Draft> {
        let g = lock(&self.m);
        g.items
            .iter()
            .find(|i| i.draft.id == id)
            .map(|i| i.draft.clone())
    }

    /// Take a draft out to apply it. The hash must be the one the person
    /// saw, and the draft must still hash to it.
    pub(crate) fn take(&self, id: Uuid, hash: [u8; 32]) -> Result<Taken> {
        let changed = || EngineError::InvalidInput("draft changed".into());
        // Hashed with no lock held.
        let seen = self.get(id).ok_or(EngineError::NotFound)?;
        if seen.hash != hash || seen.compute_hash() != hash {
            return Err(changed());
        }
        let mut g = lock(&self.m);
        let at = g
            .items
            .iter()
            .position(|i| i.draft.id == id)
            .ok_or(EngineError::NotFound)?;
        if g.items[at].draft.hash != hash {
            return Err(changed());
        }
        let item = g.items.remove(at);
        let follow = match &item.draft.data {
            DraftData::StartRoute(r) => Some(r.id),
            _ => None,
        };
        let dropped = Arc::new(OnceLock::new());
        g.out.push(Out {
            id,
            follow,
            dropped: dropped.clone(),
        });
        Ok(Taken(item, dropped))
    }

    /// It could not be applied: the draft goes back where it was. One that
    /// was dropped meanwhile ends instead, and is returned.
    pub(crate) fn restore(&self, Taken(item, dropped): Taken) -> Option<Draft> {
        let mut g = lock(&self.m);
        g.out.retain(|o| o.id != item.draft.id);
        if let Some(end) = dropped.get() {
            g.ended(&item.draft, *end, Vec::new());
            return Some(item.draft);
        }
        let at = g.items.partition_point(|i| i.seq < item.seq);
        g.items.insert(at, item);
        None
    }

    /// A draft taken out has ended.
    fn finish(&self, Taken(item, _): Taken, end: DraftEnd, saved: Vec<Uuid>) -> Draft {
        let mut g = lock(&self.m);
        g.out.retain(|o| o.id != item.draft.id);
        g.ended(&item.draft, end, saved);
        item.draft
    }

    /// Take a draft out for good. With `end` an AI app is told of it.
    fn remove(&self, id: Uuid, end: Option<DraftEnd>) -> Option<Draft> {
        let mut g = lock(&self.m);
        let at = g.items.iter().position(|i| i.draft.id == id)?;
        let d = g.items.remove(at).draft;
        if let Some(end) = end {
            g.ended(&d, end, Vec::new());
        }
        Some(d)
    }

    /// A plugin was turned off, removed or reloaded: its drafts go.
    pub(crate) fn drop_plugin(&self, plugin: &str) -> usize {
        let mut g = lock(&self.m);
        let before = g.items.len();
        g.items.retain(|i| i.draft.source.plugin() != Some(plugin));
        before - g.items.len()
    }
}

// ------------------------------------------------------------ the Engine

impl Engine {
    /// The drafts waiting for a yes, newest first. Drafts past their time are
    /// dropped first (and their plugins told).
    pub fn drafts(&self) -> Vec<Draft> {
        self.settle_expired_drafts();
        self.drafts_queue().list()
    }

    /// The drafts waiting for a yes as summaries (no points), newest first.
    /// This is what the app reads when drafts change: cheap, whatever the
    /// drafts hold.
    pub fn draft_summaries(&self) -> Vec<DraftSummary> {
        self.settle_expired_drafts();
        self.drafts_queue().summaries()
    }

    /// One waiting draft with its points, or `None` if it is gone.
    pub fn draft(&self, id: Uuid) -> Option<Draft> {
        self.drafts_queue().get(id)
    }

    /// Apply a draft, exactly as the person's tap would: `save_route`,
    /// `save_waypoint`, `save_track` or `activate_route`, with their checks.
    /// `hash` must be the one of the draft the person saw, else
    /// `InvalidInput("draft changed")`. If it fails the error is returned and
    /// the draft stays, but for a draft to follow a route that has changed
    /// or that came after another was started: that one goes. The plugin
    /// that made it is told (if it is running).
    pub fn approve_draft(&self, id: Uuid, hash: [u8; 32]) -> Result<()> {
        self.settle_expired_drafts();
        let queue = self.drafts_queue();
        // The charts or the safety depth may have changed since the check
        // the person read.
        if queue.get(id).is_some_and(|d| d.check.is_some()) {
            self.drop_old_checks();
        }
        let taken = queue.take(id, hash)?;
        let pause = lock(&queue.approve_pause).clone();
        if let Some(f) = pause {
            f();
        }
        let data = &taken.draft().data;
        let applied = check(data)
            .map_err(|e| (EngineError::InvalidInput(e), None))
            .and_then(|()| self.apply_draft_data(data, &taken.1));
        match applied {
            Ok(saved) => {
                let d = queue.finish(taken, DraftEnd::Approved, saved);
                self.draft_done(&d, true);
                // Following a route changes no saved data.
                let saves = !matches!(
                    d.data,
                    DraftData::StartRoute(_) | DraftData::PluginRun { .. }
                );
                if saves {
                    self.emit_engine(EngineEvent::DataChanged);
                }
                Ok(())
            }
            Err((e, Some(end))) => {
                let d = queue.finish(taken, end, Vec::new());
                self.draft_done(&d, false);
                Err(e)
            }
            Err((e, None)) => {
                if let Some(d) = queue.restore(taken) {
                    self.draft_done(&d, false);
                }
                Err(e)
            }
        }
    }

    /// Dismiss a draft. The plugin that made it is told (if it is running).
    pub fn dismiss_draft(&self, id: Uuid) -> Result<()> {
        self.settle_expired_drafts();
        let d = self
            .drafts_queue()
            .remove(id, Some(DraftEnd::Dismissed))
            .ok_or(EngineError::NotFound)?;
        self.draft_done(&d, false);
        Ok(())
    }

    /// The ids it saved. An error names the draft's end if it cannot stay.
    fn apply_draft_data(
        &self,
        data: &DraftData,
        dropped: &OnceLock<DraftEnd>,
    ) -> std::result::Result<Vec<Uuid>, (EngineError, Option<DraftEnd>)> {
        let stays = |e| (e, None);
        match data {
            DraftData::NewRoute(r) => self.save_route(r).map(|()| vec![r.id]).map_err(stays),
            DraftData::NewMarks(marks) => {
                let mut saved = Vec::new();
                for w in marks {
                    if let Err(e) = self.save_waypoint(w) {
                        // All or nothing: take back the ones saved.
                        for s in saved {
                            let _ = self.delete_waypoint(s);
                        }
                        return Err(stays(e));
                    }
                    saved.push(w.id);
                }
                Ok(saved)
            }
            DraftData::NewTrack(t) => self.save_track(t).map(|()| vec![t.id]).map_err(stays),
            DraftData::PluginRun {
                plugin,
                tool,
                args,
                hosts,
                file,
                ..
            } => {
                // The yes is to the plugin and the sites the person read.
                if self.plugin_hosts(plugin) != *hosts || self.plugin_file(plugin) != Some(*file) {
                    let e = EngineError::InvalidInput("The plugin has changed".into());
                    return Err((e, Some(DraftEnd::Expired)));
                }
                self.assist_approved(plugin, tool, args)
                    .map(|()| Vec::new())
                    .map_err(|why| stays(EngineError::InvalidInput(not_started(why))))
            }
            DraftData::StartRoute(proposed) => {
                let changed = |why: &str| {
                    let e = EngineError::InvalidInput(why.into());
                    (e, Some(DraftEnd::RouteChanged))
                };
                let route = match self.get_route(proposed.id) {
                    Ok(r) => r,
                    Err(EngineError::NotFound) => return Err(changed("The route was deleted")),
                    Err(e) => return Err(stays(e)),
                };
                if route != *proposed {
                    return Err(changed("The route has changed since it was proposed"));
                }
                match self.start_following(route, Some(dropped)) {
                    Ok(()) => Ok(Vec::new()),
                    // A route started while this draft was out of the queue,
                    // where it could not be dropped.
                    Err(e) if self.nav_pub().active().is_some() => {
                        Err((e, Some(DraftEnd::RouteStarted)))
                    }
                    Err(e) => Err((e, dropped.get().copied())),
                }
            }
        }
    }

    /// A draft left the queue: tell the plugin and the app.
    fn draft_done(&self, d: &Draft, approved: bool) {
        if let (Some(plugin), Some(m)) = (d.source.plugin(), self.plugin_manager()) {
            m.draft_result(plugin, d.id.to_string(), approved);
        }
        self.emit_drafts_changed();
    }

    /// Drafts past their time are dropped and their plugins told
    /// "not approved".
    fn settle_expired_drafts(&self) {
        let gone = self.drafts_queue().expire();
        for d in &gone {
            self.draft_done(d, false);
        }
    }

    // AI apps.

    /// Queue what an AI app proposes, after checking it as a plugin's is
    /// checked. Nothing is saved or followed until a person approves it.
    /// Only a draft to follow a route takes `core`, for one snapshot.
    pub fn add_ai_draft(&self, d: &AiDraft) -> std::result::Result<DraftSummary, AiDraftRefused> {
        let queue = self.drafts_queue();
        self.settle_expired_drafts();
        let now = queue.now();
        let (now_ms, made_ms) = (now.timestamp_millis(), d.made.timestamp_millis());
        let lifetime = match d.what {
            AiDraftData::New(_) => LIFETIME_MS,
            AiDraftData::StartRoute(_) | AiDraftData::PluginRun { .. } => FOLLOW_LIFETIME_MS,
        };
        if made_ms.saturating_sub(now_ms) > MAX_AHEAD_MS
            || now_ms.saturating_sub(made_ms) >= lifetime
        {
            return Err(AiDraftRefused::Expired);
        }
        let source = DraftSource::Ai(d.app);
        if !queue.has_room(&source) {
            return Err(AiDraftRefused::TooMany);
        }
        let (data, note) = match &d.what {
            AiDraftData::New(ProposedData::NewTrack(_)) => {
                return Err(AiDraftRefused::Bad("a track can't be proposed".into()));
            }
            AiDraftData::New(new) => {
                let proposal = DraftProposal {
                    data: new.clone(),
                    note: d.note.clone(),
                };
                build(&proposal, now).map_err(AiDraftRefused::Bad)?
            }
            AiDraftData::StartRoute(id) => {
                let data = DraftData::StartRoute(self.route_to_propose(*id)?);
                check(&data).map_err(AiDraftRefused::Bad)?;
                (data, clean_note(&d.note))
            }
            AiDraftData::PluginRun {
                plugin,
                tool,
                args,
                asks,
            } => {
                let data = self.plugin_run_draft(plugin, tool, args, asks)?;
                (data, clean_note(&d.note))
            }
        };
        let follow = matches!(data, DraftData::StartRoute(_));
        let name = clean_name(&d.app_name, "AI app");
        let draft = queue
            .push(d.id, source, name, data, note, made_ms.min(now_ms))
            .map_err(|e| match e {
                AddError::TooMany => AiDraftRefused::TooMany,
                AddError::TooMuch => AiDraftRefused::Bad(TOO_LARGE.into()),
                AddError::Known => AiDraftRefused::Bad(ALREADY_KNOWN.into()),
            })?;
        if let DraftData::StartRoute(proposed) = &draft.data {
            let pause = lock(&queue.propose_pause).clone();
            if let Some(f) = pause {
                f();
            }
            // The route edited or deleted since it was read found no draft
            // to drop.
            let refused = match self.get_route(proposed.id) {
                Ok(now) if now == *proposed => None,
                Ok(_) => Some(AiDraftRefused::Bad(
                    "the route changed as it was proposed".into(),
                )),
                Err(EngineError::NotFound) => Some(AiDraftRefused::NoSuchRoute),
                Err(_) => Some(AiDraftRefused::NotReady),
            };
            if let Some(why) = refused {
                queue.remove(d.id, None);
                return Err(why);
            }
        }
        // A route started since the snapshot found no draft to drop.
        if follow && self.nav_pub().active().is_some() {
            queue.remove(d.id, None);
            return Err(AiDraftRefused::Following);
        }
        self.emit_drafts_changed();
        Ok((&draft).into())
    }

    fn plugin_hosts(&self, plugin: &str) -> Vec<String> {
        self.plugin_manager()
            .map(|m| m.shared.plugin_hosts(plugin))
            .unwrap_or_default()
    }

    /// The hash of the installed plugin's component.
    fn plugin_file(&self, plugin: &str) -> Option<[u8; 32]> {
        let row = self.plugin_manager()?.store()?.get(plugin).ok()??;
        Some(row.sha256)
    }

    /// The draft to run `tool` of `plugin`. The name and the sites are the
    /// installed plugin's own, never the caller's.
    fn plugin_run_draft(
        &self,
        plugin: &str,
        tool: &str,
        args: &str,
        asks: &str,
    ) -> std::result::Result<DraftData, AiDraftRefused> {
        let no = |why: &str| AiDraftRefused::Plugin(why.to_string());
        // Refused, never cut.
        check_ask_line(asks).map_err(AiDraftRefused::Plugin)?;
        let running = self.assist_plugins().into_iter().find(|p| p.id == plugin);
        let running = running.ok_or_else(|| no("That plugin is not running."))?;
        if !running
            .tools
            .iter()
            .any(|t| t.name == tool && t.uses_network)
        {
            return Err(no("That plugin has no such download."));
        }
        let data = DraftData::PluginRun {
            plugin: plugin.to_string(),
            name: clean_name(&running.name, "Plugin"),
            tool: tool.to_string(),
            args: args.to_string(),
            asks: asks.to_string(),
            hosts: self.plugin_hosts(plugin),
            file: self
                .plugin_file(plugin)
                .ok_or_else(|| no("That plugin is not installed."))?,
        };
        check(&data).map_err(AiDraftRefused::Plugin)?;
        Ok(data)
    }

    /// The saved route an AI proposes to follow, if one may be proposed now.
    fn route_to_propose(&self, id: Uuid) -> std::result::Result<Route, AiDraftRefused> {
        let now = self.nav_snapshot();
        if !now.safety_open {
            return Err(AiDraftRefused::NotReady);
        }
        if matches!(now.mob, MobState::Active(_)) {
            return Err(AiDraftRefused::Mob);
        }
        if now.following.is_some() {
            return Err(AiDraftRefused::Following);
        }
        self.get_route(id).map_err(|e| match e {
            EngineError::NotFound => AiDraftRefused::NoSuchRoute,
            _ => AiDraftRefused::NotReady,
        })
    }

    /// Check one AI draft against the charts, if one needs it: it is new, or
    /// the charts or the safety depth have changed. False: none does, or the
    /// charts are not read yet. Takes seconds for a long route, so it is
    /// called on a thread of its own. Never takes `core`.
    pub fn check_ai_draft(&self) -> bool {
        self.check_ai_draft_unless(&|| false)
    }

    /// [`Engine::check_ai_draft`], given up (false, the draft stays
    /// unchecked) as soon as `stop` says so: it is asked between parts of a
    /// long route and between tries, so a window that closes is not held.
    pub fn check_ai_draft_unless(&self, stop: &dyn Fn() -> bool) -> bool {
        let Some(key) = self.drop_old_checks() else {
            return false;
        };
        let queue = self.drafts_queue();
        let Some((id, points)) = queue.next_unchecked() else {
            return false;
        };
        let pause = lock(&queue.check_pause).clone();
        let found = catch_unwind(AssertUnwindSafe(|| {
            if let Some(f) = pause {
                f();
            }
            self.check_draft_route(&points, key, stop)
        }))
        .unwrap_or_else(|_| Some(DraftCheck::Failed(CHECK_FAILED.into())));
        let Some(found) = found else {
            return false;
        };
        // If the charts changed meanwhile it stays unchecked for the next call.
        if self.chart_check_key() == Some(key) && queue.set_check(id, found, key) {
            self.emit_drafts_changed();
        }
        true
    }

    /// `None`: `stop` said to give up.
    fn check_draft_route(
        &self,
        points: &[LatLon],
        key: ChartCheckKey,
        stop: &dyn Fn() -> bool,
    ) -> Option<DraftCheck> {
        let min_depth_m = key.safety_depth_m();
        let wire = |p: LatLon| dhruva_plugin_protocol::LatLon {
            lat_deg: p.lat,
            lon_deg: p.lon,
        };
        let segments: Vec<ChartSegment> = points
            .windows(2)
            .map(|w| ChartSegment {
                from: wire(w[0]),
                to: wire(w[1]),
            })
            .collect();
        let too_long = || DraftCheck::Failed("The route is too long to check.".into());
        if segments.len() > MAX_CHECK_SEGMENTS {
            return Some(too_long());
        }
        let asked = asked(min_depth_m);
        let options = ChartOptions {
            min_depth_m,
            clearance_m: asked.clearance_m,
        };
        let started = Instant::now();
        let mut results = Vec::with_capacity(segments.len());
        for legs in segments.chunks(CHECK_CHUNK) {
            loop {
                if stop() {
                    return None;
                }
                let test_busy = self.drafts_queue().check_busy.load(Ordering::SeqCst);
                let answer = if test_busy {
                    Err(HostError::Busy)
                } else {
                    self.check_chart_segments(legs, &options)
                };
                match answer {
                    Ok(r) if r.len() == legs.len() => {
                        results.extend(r);
                        break;
                    }
                    Err(HostError::Busy) if !test_busy && started.elapsed() < CHECK_LIMIT => {
                        std::thread::sleep(CHECK_RETRY);
                    }
                    Err(HostError::Busy) => return Some(DraftCheck::Failed(CHECK_BUSY.into())),
                    Err(HostError::TooLarge) => return Some(too_long()),
                    Ok(_) | Err(_) => return Some(DraftCheck::Failed(CHECK_FAILED.into())),
                }
            }
        }
        let (mut missing, unread) = self.chart_gaps();
        // A card of pictures only takes no depth with it.
        missing.retain(|d| !self.holds_no_depths(d));
        let mut gaps = Vec::new();
        if key.depth_unread() {
            gaps.push(format!(
                "Dhruva couldn't read your saved safety depth, so it used {min_depth_m:.1} m."
            ));
        }
        if !missing.is_empty() {
            let names: Vec<_> = missing
                .iter()
                .map(|d| d.file_name().unwrap_or(d.as_os_str()).to_string_lossy())
                .collect();
            gaps.push(folders_missing(names.iter().map(|n| n.as_ref())));
        }
        let everywhere = self.chart_unread_everywhere();
        // A missing folder has its own line.
        if everywhere && missing.is_empty() {
            gaps.push("Some charts could not be read. No leg is called clear.".to_string());
        } else if unread {
            gaps.push("Some charts could not be read.".to_string());
        }
        let with_gaps = |legs: usize| findings_and_gaps(&results, asked, legs, &gaps, everywhere);
        Some(DraftCheck::Done {
            worst: with_gaps(WARNING_LEGS).into_iter().next(),
            findings: with_gaps(NOTE_LEGS),
            min_depth_m,
        })
    }

    /// What drafts are checked against now (`None` before the first chart
    /// scan has ended). A check against anything else no longer counts.
    fn drop_old_checks(&self) -> Option<ChartCheckKey> {
        // Finding out what the charts are opens them: not for nothing.
        if !self.drafts_queue().has_checks() {
            return None;
        }
        let key = self.chart_check_key()?;
        if self.drafts_queue().stale(key) {
            self.emit_drafts_changed();
        }
        Some(key)
    }

    /// Drop the AI drafts past their time, the ones to follow a route while
    /// a route is followed, and those `keep` refuses (by app, kind and, for a
    /// plugin's download, the plugin's id). Of the last no end is recorded.
    /// Never takes `core`; `keep` is called with no lock held.
    pub fn settle_ai_drafts(&self, keep: &dyn Fn(Uuid, DraftKind, Option<&str>) -> bool) {
        self.settle_expired_drafts();
        // A followed route can come back late, when the safety file opens.
        if self.nav_pub().active().is_some() {
            self.drop_follow_drafts(None, DraftEnd::RouteStarted);
        }
        let queue = self.drafts_queue();
        let mut any = false;
        for d in queue.summaries() {
            let plugin = d.run_plugin.as_deref();
            if d.source.ai().is_some_and(|app| !keep(app, d.kind, plugin)) {
                any |= queue.remove(d.id, None).is_some();
            }
        }
        if any {
            self.emit_drafts_changed();
        }
    }

    /// Drop the AI drafts to follow a route, or to download, that `gone`
    /// names (by app and draft): they were taken back. No end is recorded. One that is being
    /// approved is out of the queue and stays.
    pub fn drop_ai_follows(&self, gone: &dyn Fn(Uuid, Uuid) -> bool) {
        let queue = self.drafts_queue();
        let mut any = false;
        for d in queue.summaries() {
            let asked_now = matches!(d.kind, DraftKind::StartRoute | DraftKind::PluginRun);
            let app = d.source.ai().filter(|_| asked_now);
            if app.is_some_and(|app| gone(app, d.id)) {
                any |= queue.remove(d.id, None).is_some();
            }
        }
        if any {
            self.emit_drafts_changed();
        }
    }

    /// Whether [`Engine::check_ai_draft`] has a draft to check now.
    pub fn ai_draft_check_due(&self) -> bool {
        self.drop_old_checks().is_some() && self.drafts_queue().next_unchecked().is_some()
    }

    /// How AI drafts ended since the last call, the oldest first: the latest
    /// 500 at most.
    pub fn take_ai_ends(&self) -> Vec<AiDraftEnd> {
        std::mem::take(&mut lock(&self.drafts_queue().m).ends).into()
    }

    /// Route `route` was edited or deleted, or a route was started (`None`).
    /// Called with no lock held.
    pub(crate) fn drop_follow_drafts(&self, route: Option<Uuid>, end: DraftEnd) {
        self.tell_follow_drafts(self.mark_follow_drafts(route, end));
    }

    /// The drop alone, to do while the lock of the change is still held
    /// (the queue's lock takes no other). True if the queue lost one, to
    /// tell with `tell_follow_drafts` when the lock is let go.
    pub(crate) fn mark_follow_drafts(&self, route: Option<Uuid>, end: DraftEnd) -> bool {
        self.drafts_queue().drop_follow(route, end)
    }

    pub(crate) fn tell_follow_drafts(&self, dropped: bool) {
        if dropped {
            self.emit_drafts_changed();
        }
    }

    fn emit_drafts_changed(&self) {
        self.emit_engine(EngineEvent::Plugins(PluginEvent::DraftsChanged));
    }

    /// Test hook: `pause` runs in `approve_draft` when the draft is out of
    /// the queue and not applied yet, with no lock held.
    #[doc(hidden)]
    pub fn set_approve_pause(&self, pause: Option<InstallPause>) {
        *lock(&self.drafts_queue().approve_pause) = pause;
    }

    /// Test hook: `pause` runs inside the chart check of a draft, where a
    /// panic is caught.
    #[doc(hidden)]
    pub fn set_check_pause(&self, pause: Option<InstallPause>) {
        *lock(&self.drafts_queue().check_pause) = pause;
    }

    /// Test hook: `pause` runs after a follow draft is queued.
    #[doc(hidden)]
    pub fn set_propose_pause(&self, pause: Option<InstallPause>) {
        *lock(&self.drafts_queue().propose_pause) = pause;
    }

    /// Test hook: the chart check of drafts is too busy to answer.
    #[doc(hidden)]
    pub fn set_check_busy(&self, busy: bool) {
        self.drafts_queue().check_busy.store(busy, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::EngineConfig;

    /// The wall clock stands still: the steady one still ages the draft.
    #[test]
    fn a_draft_ages_while_the_wall_clock_stands_still() {
        let mut age = Age::new(1_000, 6_000);
        assert!(age.at(1_000, 6_000) < 5_500);
        age.queued = Instant::now()
            .checked_sub(Duration::from_secs(10))
            .expect("up for 10 s");
        let now = age.at(1_000, 6_000);
        assert!((15_000..16_000).contains(&now), "{now}");
    }

    /// `merge_safety` publishes a route that was followed before a restart
    /// without going through `activate_route`, so nothing drops the draft
    /// then: the next settle must.
    #[test]
    fn follow_dropped_when_a_route_comes_back_late() {
        let dir = tempfile::TempDir::new().unwrap();
        let e = Engine::open(EngineConfig {
            no_tick_thread: true,
            no_tides: true,
            plugins_disabled: true,
            plugin_copies: false,
            ..EngineConfig::new(dir.path().join("data"), vec![])
        })
        .unwrap();
        let point = Waypoint {
            id: Uuid::new_v4(),
            name: "A".into(),
            pos: LatLon {
                lat: 15.5,
                lon: 73.8,
            },
            sym: None,
            note: None,
            created: None,
            eta: None,
        };
        let route = Route {
            id: Uuid::new_v4(),
            name: "Home".into(),
            points: vec![point],
        };
        e.save_route(&route).unwrap();
        let draft = AiDraft {
            id: Uuid::new_v4(),
            app: Uuid::new_v4(),
            app_name: "App".into(),
            made: Utc::now(),
            what: AiDraftData::StartRoute(route.id),
            note: None,
        };
        e.add_ai_draft(&draft).unwrap();
        e.settle_ai_drafts(&|_, _, _| true);
        assert_eq!(e.drafts().len(), 1, "nothing is followed yet");
        e.nav_pub()
            .set_active(Some(crate::plugins::services::ActiveInfo {
                id: Uuid::new_v4().to_string(),
                name: "Earlier".into(),
                legs: 0,
                length_nm: 0.0,
                points: vec![],
            }));
        e.settle_ai_drafts(&|_, _, _| true);
        assert!(e.drafts().is_empty());
        let ends: Vec<_> = e.take_ai_ends().into_iter().map(|x| x.end).collect();
        assert_eq!(ends, [DraftEnd::RouteStarted]);
    }
}
