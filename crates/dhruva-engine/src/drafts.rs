// SPDX-License-Identifier: GPL-3.0-or-later

//! The drafts queue (plugin design §9.5, plan Task 12).
//!
//! A plugin (later an AI client) cannot change the route, the marks or the
//! alarms. It can only *propose*: the proposal waits here as a draft until a
//! person taps Approve. Then the engine makes the same call a tap would
//! (`save_route`, `save_waypoint`, `save_track`).
//!
//! One exception: a route the plugin proposes while it hears of a press on
//! its own button that says it saves (`Engine::plugin_press_save`, which
//! the engine checks) is marked `pressed`. The person has said yes with that
//! press, so the app saves it at once (`Engine::save_pressed_draft`) and
//! offers Undo (`Engine::undo_saved_draft`). Only routes, one per press.
//!
//! - A draft never changes once made. It carries a hash of what the app shows
//!   (the data, the engine's summary, the note and the source name); approve
//!   with another hash is refused, and the hash is checked again first.
//! - The summary is written here, from the data and the source's name
//!   (cleaned and cut as a route name is). Whatever text the plugin adds is
//!   the `note`, plain text of at most 300 characters, shown quoted.
//! - Ids are the engine's. A plugin cannot choose the id of a route, a mark
//!   or a track, so approving can never overwrite one that exists.
//! - At most 20 drafts per source, 24 hours each, kept in memory only, and
//!   at most 4 MiB of them (estimated) per source: see [`MAX_BYTES_PER_SOURCE`].
//!
//! The queue has its own small lock. It is never held together with the
//! engine's `core` lock, and a plugin's proposal never takes `core`.

use std::sync::Mutex;

use chrono::{DateTime, Utc};
use dhruva_core::{LatLon, distance_nm};
use dhruva_plugin_protocol::{
    DraftProposal, MAX_FEATURE_POINTS, MAX_LABEL_CHARS, MAX_MARKS_IN_BOX, MAX_POINT_NOTE_CHARS,
    ProposedData, check_eta_ms,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::engine::{Clock, Engine, EngineEvent};
use crate::error::EngineError;
use crate::model::{Route, Track, TrackPoint, Waypoint};
use crate::plugins::PluginEvent;
use crate::plugins::notices::cut_chars;
use crate::plugins::services::strip_text;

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
/// Longest note, in characters.
pub const MAX_NOTE_CHARS: usize = 300;
/// Most points in a proposed route or track.
pub const MAX_POINTS: usize = MAX_FEATURE_POINTS;
/// Most marks in one proposal.
pub const MAX_MARKS: usize = MAX_MARKS_IN_BOX;

type Result<T> = std::result::Result<T, EngineError>;

/// Who made a draft. Stage 6 adds `Ai(String)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftSource {
    /// A plugin id.
    Plugin(String),
}

impl DraftSource {
    /// The plugin that made it, if it was one.
    pub fn plugin(&self) -> Option<&str> {
        match self {
            DraftSource::Plugin(id) => Some(id),
        }
    }
}

/// What a draft would do. Stage 6 adds `ActivateRoute(Uuid)` and
/// `ArmAnchor { at, radius_m }`, each with its own failure-path tests.
#[derive(Debug, Clone, PartialEq)]
pub enum DraftData {
    NewRoute(Route),
    NewMarks(Vec<Waypoint>),
    NewTrack(Track),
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
    /// Written by the engine from `data` and the source name.
    pub summary: String,
    pub created_ms: i64,
    /// Covers the data, summary, note and source name.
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
        DraftData::NewRoute(r) => {
            size_of::<Route>() + r.name.len() + r.points.iter().map(waypoint).sum::<usize>()
        }
        DraftData::NewMarks(m) => m.iter().map(waypoint).sum(),
        DraftData::NewTrack(t) => {
            size_of::<Track>() + t.name.len() + t.points.len() * size_of::<TrackPoint>()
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
}

/// A draft as the app lists it: everything but its points, which are many
/// (up to 10,000) and are asked for one draft at a time ([`Engine::draft`]).
#[derive(Debug, Clone, PartialEq)]
pub struct DraftSummary {
    pub id: Uuid,
    pub source: DraftSource,
    pub source_name: String,
    pub kind: DraftKind,
    /// The route's or track's name; none for marks.
    pub name: Option<String>,
    pub point_count: usize,
    pub summary: String,
    pub note: Option<String>,
    pub created_ms: i64,
    pub hash: [u8; 32],
}

impl From<&Draft> for DraftSummary {
    fn from(d: &Draft) -> Self {
        let (kind, name, point_count) = match &d.data {
            DraftData::NewRoute(r) => (DraftKind::Route, Some(r.name.clone()), r.points.len()),
            DraftData::NewMarks(m) => (DraftKind::Marks, None, m.len()),
            DraftData::NewTrack(t) => (DraftKind::Track, Some(t.name.clone()), t.points.len()),
        };
        DraftSummary {
            id: d.id,
            source: d.source.clone(),
            source_name: d.source_name.clone(),
            kind,
            name,
            point_count,
            summary: d.summary.clone(),
            note: d.note.clone(),
            created_ms: d.created_ms,
            hash: d.hash,
        }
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

/// A name as it is shown: plain text, no quote marks (they would let a name
/// close the summary's own quotes), whitespace runs made one space, at most
/// 200 characters, or `fallback`.
fn clean_name(s: &str, fallback: &str) -> String {
    let plain: String = strip_text(s)
        .chars()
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
        .collect();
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
    cut_chars(s, MAX_SUMMARY_NAME_CHARS).trim_end().to_string()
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
    let n = cut_chars(&strip_text(s), max);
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

/// The sentence the person reads: what is proposed and by whom. The source
/// name comes from the plugin, so it is cleaned and cut as any name is: it
/// cannot push the facts after it off the screen.
pub fn summarise(data: &DraftData, source_name: &str) -> String {
    let from = summary_name(&clean_name(source_name, "a plugin"));
    match data {
        DraftData::NewRoute(r) => format!(
            "New route from {from}: {} {}, {:.1} nm",
            r.points.len().saturating_sub(1),
            if r.points.len() == 2 { "leg" } else { "legs" },
            path_nm(r.points.iter().map(|p| p.pos))
        ),
        DraftData::NewMarks(m) if m.len() == 1 => format!("1 new mark from {from}"),
        DraftData::NewMarks(m) => format!("{} new marks from {from}", m.len()),
        DraftData::NewTrack(t) => format!(
            "New track from {from}: {:.1} nm",
            crate::store::track_length_nm(&t.points)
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
) -> [u8; 32] {
    let mut h = Sha256::new();
    put(&mut h, b"dhruva-draft-1");
    match source {
        DraftSource::Plugin(id) => {
            put(&mut h, b"plugin");
            put(&mut h, id.as_bytes());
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
            put(&mut h, r.id.as_bytes());
            put(&mut h, r.name.as_bytes());
            h.update((r.points.len() as u64).to_le_bytes());
            r.points.iter().for_each(|w| put_waypoint(&mut h, w));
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
    }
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
}

struct Item {
    seq: u64,
    draft: Draft,
    /// [`estimated_bytes`] of the draft, made once.
    bytes: usize,
    /// The person's press said yes to saving it (a route only).
    pressed: bool,
}

#[derive(Default)]
struct Inner {
    next_seq: u64,
    items: Vec<Item>,
}

/// A draft taken out to be applied; `restore` puts it back if that fails.
pub(crate) struct Taken {
    seq: u64,
    bytes: usize,
    pub draft: Draft,
}

/// The last route saved by a press, for Undo. In memory only.
struct Saved {
    draft: Uuid,
    source: DraftSource,
    /// As the data file gave it back.
    route: Route,
}

pub struct Drafts {
    clock: Clock,
    m: Mutex<Inner>,
    saved: Mutex<Option<Saved>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drafts {
    pub fn new(clock: Clock) -> Self {
        Drafts {
            clock,
            m: Mutex::new(Inner::default()),
            saved: Mutex::new(None),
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
        let summary = summarise(&data, &source_name);
        let bytes = estimated_bytes(&data, note.as_deref(), &summary);
        let hash = hash_of(&source, &source_name, &data, &note, &summary);
        let mut g = lock(&self.m);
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
            id: Uuid::new_v4(),
            source,
            source_name,
            data,
            note,
            summary,
            created_ms,
            hash,
        };
        g.next_seq += 1;
        let seq = g.next_seq;
        g.items.push(Item {
            seq,
            draft: draft.clone(),
            bytes,
            pressed: false,
        });
        Ok(draft)
    }

    /// A person's press said yes to saving this draft.
    pub(crate) fn mark_pressed(&self, id: Uuid) {
        let mut g = lock(&self.m);
        if let Some(i) = g.items.iter_mut().find(|i| i.draft.id == id) {
            i.pressed = true;
        }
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

    /// Drafts older than 24 hours leave the queue; they are returned so the
    /// plugin can be told.
    pub(crate) fn expire(&self) -> Vec<Draft> {
        let now = self.now().timestamp_millis();
        let mut g = lock(&self.m);
        let mut gone = Vec::new();
        let mut i = 0;
        while i < g.items.len() {
            if now.saturating_sub(g.items[i].draft.created_ms) >= LIFETIME_MS {
                gone.push(g.items.remove(i).draft);
            } else {
                i += 1;
            }
        }
        gone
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
        let mut g = lock(&self.m);
        let at = g
            .items
            .iter()
            .position(|i| i.draft.id == id)
            .ok_or(EngineError::NotFound)?;
        let d = &g.items[at].draft;
        if d.hash != hash || d.compute_hash() != hash {
            return Err(EngineError::InvalidInput("draft changed".into()));
        }
        Ok(g.items.remove(at).into())
    }

    /// Take out a draft a press said yes to. Any other stays where it is.
    pub(crate) fn take_pressed(&self, id: Uuid) -> Result<Taken> {
        let mut g = lock(&self.m);
        let at = g
            .items
            .iter()
            .position(|i| i.draft.id == id)
            .ok_or(EngineError::NotFound)?;
        if !g.items[at].pressed {
            return Err(EngineError::InvalidInput(
                "this draft waits for your approval".into(),
            ));
        }
        Ok(g.items.remove(at).into())
    }

    /// The save failed: the draft goes back where it was, to wait like any
    /// other.
    pub(crate) fn restore(&self, t: Taken) {
        let mut g = lock(&self.m);
        let at = g.items.partition_point(|i| i.seq < t.seq);
        g.items.insert(
            at,
            Item {
                seq: t.seq,
                draft: t.draft,
                bytes: t.bytes,
                pressed: false,
            },
        );
    }

    pub(crate) fn remove(&self, id: Uuid) -> Option<Draft> {
        let mut g = lock(&self.m);
        let at = g.items.iter().position(|i| i.draft.id == id)?;
        Some(g.items.remove(at).draft)
    }

    /// A plugin was turned off, removed or reloaded: its drafts go.
    pub(crate) fn drop_plugin(&self, plugin: &str) -> usize {
        let mut g = lock(&self.m);
        let before = g.items.len();
        g.items.retain(|i| i.draft.source.plugin() != Some(plugin));
        before - g.items.len()
    }
}

impl From<Item> for Taken {
    fn from(i: Item) -> Self {
        Taken {
            seq: i.seq,
            bytes: i.bytes,
            draft: i.draft,
        }
    }
}

// ------------------------------------------------------------ the Engine

impl Engine {
    /// The drafts waiting for a yes, newest first. Drafts older than 24 hours
    /// are dropped first (and their plugins told).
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
    /// `save_waypoint` or `save_track`, with their checks. `hash` must be the
    /// one of the draft the person saw, else `InvalidInput("draft changed")`.
    /// If saving fails the error is returned and the draft stays. The plugin
    /// that made it is told (if it is running).
    pub fn approve_draft(&self, id: Uuid, hash: [u8; 32]) -> Result<()> {
        self.settle_expired_drafts();
        let taken = self.drafts_queue().take(id, hash)?;
        self.apply_taken(taken)
    }

    /// Save a route a person's press said yes to (`PluginEvent::
    /// DraftToSave`), as approving it would. `InvalidInput` for a draft no
    /// press marked. If saving fails the error is returned and the draft
    /// waits for Approve like any other.
    pub fn save_pressed_draft(&self, id: Uuid) -> Result<()> {
        self.settle_expired_drafts();
        let taken = self.drafts_queue().take_pressed(id)?;
        let source = taken.draft.source.clone();
        let DraftData::NewRoute(route) = taken.draft.data.clone() else {
            // Only routes are marked.
            self.drafts_queue().restore(taken);
            return Err(EngineError::InvalidInput("this is not a route".into()));
        };
        if let Err(e) = self.apply_taken(taken) {
            self.emit_engine(EngineEvent::Plugins(PluginEvent::DraftsChanged));
            return Err(e);
        }
        // Undo compares with the file, so it keeps what the file holds.
        let route = self.get_route(route.id).unwrap_or(route);
        *lock(&self.drafts_queue().saved) = Some(Saved {
            draft: id,
            source,
            route,
        });
        Ok(())
    }

    /// Take back the last route saved by [`Engine::save_pressed_draft`], if
    /// it is as it was saved and is not being followed (also not held by man
    /// overboard to be resumed). The plugin is told the draft was not
    /// approved, so it may offer to save it again. `NotFound` for any other
    /// draft, and the second time.
    pub fn undo_saved_draft(&self, id: Uuid) -> Result<()> {
        let saved = {
            let mut g = lock(&self.drafts_queue().saved);
            if g.as_ref().is_none_or(|s| s.draft != id) {
                return Err(EngineError::NotFound);
            }
            g.take().ok_or(EngineError::NotFound)?
        };
        if let Err(e) = self.delete_route_as_saved(&saved.route) {
            // Still there: it may be undone later, unless a newer one is.
            lock(&self.drafts_queue().saved).get_or_insert(saved);
            return Err(e);
        }
        if let (Some(plugin), Some(m)) = (saved.source.plugin(), self.plugin_manager()) {
            m.draft_result(plugin, id.to_string(), false);
        }
        self.emit_engine(EngineEvent::DataChanged);
        Ok(())
    }

    fn apply_taken(&self, taken: Taken) -> Result<()> {
        let applied = check(&taken.draft.data)
            .map_err(EngineError::InvalidInput)
            .and_then(|()| self.apply_draft_data(&taken.draft.data));
        match applied {
            Ok(()) => {
                self.draft_done(&taken.draft, true);
                self.emit_engine(EngineEvent::DataChanged);
                Ok(())
            }
            Err(e) => {
                self.drafts_queue().restore(taken);
                Err(e)
            }
        }
    }

    /// Dismiss a draft. The plugin that made it is told (if it is running).
    pub fn dismiss_draft(&self, id: Uuid) -> Result<()> {
        self.settle_expired_drafts();
        let d = self
            .drafts_queue()
            .remove(id)
            .ok_or(EngineError::NotFound)?;
        self.draft_done(&d, false);
        Ok(())
    }

    fn apply_draft_data(&self, data: &DraftData) -> Result<()> {
        match data {
            DraftData::NewRoute(r) => self.save_route(r),
            DraftData::NewMarks(marks) => {
                let mut saved = Vec::new();
                for w in marks {
                    if let Err(e) = self.save_waypoint(w) {
                        // All or nothing: take back the ones saved.
                        for s in saved {
                            let _ = self.delete_waypoint(s);
                        }
                        return Err(e);
                    }
                    saved.push(w.id);
                }
                Ok(())
            }
            DraftData::NewTrack(t) => self.save_track(t),
        }
    }

    /// A draft left the queue: tell the plugin and the app.
    fn draft_done(&self, d: &Draft, approved: bool) {
        if let (Some(plugin), Some(m)) = (d.source.plugin(), self.plugin_manager()) {
            m.draft_result(plugin, d.id.to_string(), approved);
        }
        self.emit_engine(EngineEvent::Plugins(PluginEvent::DraftsChanged));
    }

    /// Drafts past their 24 hours are dropped and their plugins told
    /// "not approved".
    fn settle_expired_drafts(&self) {
        let gone = self.drafts_queue().expire();
        for d in &gone {
            self.draft_done(d, false);
        }
    }
}
