// SPDX-License-Identifier: GPL-3.0-or-later

//! Proposals: a route, marks, or following a saved route. Each is a file that
//! waits for a person in Dhruva. Nothing here saves or starts anything.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::live::ask;
use super::route::saved_route;
use super::{
    Answer, Ctx, Dhruva, FromFiles, NAVIGATION, NOTHING_SAVED, ROUTES_OFF, ToolError, clean,
    from_files, text, utc,
};
use crate::drafts_box::{BoxError, BoxPoint, DraftBox, DraftState, Proposal};
use crate::live::{Ask, No, Reached, Told};

macro_rules! nothing {
    () => {
        "Nothing is saved or started until a person approves it in Dhruva."
    };
}
const NOTHING: &str = nothing!();
const NOT_SET_UP: &str = "Dhruva is not set up on this computer, so nobody could approve a \
     proposal. Nothing was made.";
const WAITS: &str = "The draft waits. A person sees it when Dhruva next opens on this computer.";
const MUST_BE_OPEN: &str = concat!(
    "Dhruva must be open to propose following a route. ",
    nothing!()
);
/// For a proposal that ran out of time: it may have arrived.
pub(crate) const LATE: &str = concat!("Look at my_drafts before you propose again. ", nothing!());
const BUSY_PROPOSAL: &str = concat!("Dhruva is busy. Ask again in a few seconds. ", nothing!());
const VERSIONS_PROPOSAL: &str = concat!(
    "Dhruva and its MCP server are different versions. Restart both. ",
    nothing!()
);
const COULD_NOT: &str = concat!(
    "Dhruva could not do that. Look at my_drafts before you propose again. ",
    nothing!()
);

/// The texts of this file that may reach an AI app, with those `put` gives.
pub(crate) const TEXTS: &[&str] = &[
    NOT_SET_UP,
    MUST_BE_OPEN,
    LATE,
    BUSY_PROPOSAL,
    VERSIONS_PROPOSAL,
    COULD_NOT,
    "20 proposals are already waiting. A person must answer some first.",
    "A route takes 2 to 500 points.",
    "A draft takes 1 to 200 marks.",
    "A position is not on the Earth.",
    "The note is over 300 characters.",
    "The proposal is too big.",
];

/// A point of a proposed route.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoutePoint {
    /// Latitude in decimal degrees, -90 to 90, north positive.
    pub lat_deg: f64,
    /// Longitude in decimal degrees, -180 to 180, east positive.
    pub lon_deg: f64,
    /// A name for the point.
    #[serde(default)]
    pub name: Option<String>,
}

/// A proposed mark.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MarkPoint {
    /// Latitude in decimal degrees, -90 to 90, north positive.
    pub lat_deg: f64,
    /// Longitude in decimal degrees, -180 to 180, east positive.
    pub lon_deg: f64,
    /// The mark's name.
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposeRouteArgs {
    /// The route's name.
    pub name: String,
    /// Its points in order, 2 to 500 of them.
    pub points: Vec<RoutePoint>,
    /// What the person should know, at most 300 characters.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposeMarksArgs {
    /// The marks, 1 to 200 of them.
    pub points: Vec<MarkPoint>,
    /// What the person should know, at most 300 characters.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposeFollowArgs {
    /// The saved route, by its id or its name.
    pub route: String,
    /// What the person should know, at most 300 characters.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Serialize)]
struct Proposed {
    draft_id: Uuid,
    state: DraftState,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<FromFiles>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    nothing_saved: &'static str,
    source: &'static str,
    age_s: u32,
    note: &'static str,
}

/// The app's box and its key's hash, where a person could ever approve.
fn drafts<'a, 'b>(ctx: &'a Ctx<'b>) -> Result<(&'a Dhruva<'b>, DraftBox), ToolError> {
    match &ctx.dhruva {
        Some(d) if ctx.saved.is_some_and(|s| s.exists()) => {
            Ok((d, DraftBox::at(d.own_dir, d.app.id)))
        }
        _ => Err(ToolError::NotReady(NOT_SET_UP.into())),
    }
}

/// Put the file, then have an open Dhruva read it.
fn propose(ctx: &Ctx, what: Proposal, note: Option<&str>) -> Result<Answer, ToolError> {
    let (d, drafts) = drafts(ctx)?;
    let follow = matches!(what, Proposal::Follow { .. });
    let before = drafts.waiting();
    let id = drafts
        .put(&d.app.key_sha256, &what, note, ctx.now)
        .map_err(|e| match e {
            BoxError::Io(e) => ToolError::Failed(e.to_string()),
            e => ToolError::BadInput(e.to_string()),
        })?;
    let got = ask(d, &Ask::Draft { id });
    // A follow draft needs a yes now. One that had it before stays.
    if follow && !matches!(got, Reached::Told(Told::Draft(_))) && !before.contains(&id) {
        drafts
            .take_back(id)
            .map_err(|e| ToolError::Failed(e.to_string()))?;
    }
    let proposed = |message, summary, warning| {
        text(&Proposed {
            draft_id: id,
            state: DraftState::Waiting,
            message,
            summary,
            warning,
            nothing_saved: NOTHING,
            source: "Proposed by this app just now.",
            age_s: 0,
            note: NAVIGATION,
        })
    };
    let cant = |why: &str| Err(ToolError::NotReady(why.to_string()));
    match got {
        Reached::Told(Told::Draft(told)) => proposed(
            None,
            Some(from_files(&told.summary)),
            told.warning.as_deref().map(clean),
        ),
        Reached::Closed if follow => cant(MUST_BE_OPEN),
        Reached::Closed => proposed(Some(WAITS), None, None),
        Reached::Told(_) | Reached::NoAnswer => cant(LATE),
        Reached::No(No::Busy) => cant(BUSY_PROPOSAL),
        Reached::No(No::Version) => cant(VERSIONS_PROPOSAL),
        Reached::No(No::Refused(why)) => Err(ToolError::Refused(format!("{why} {NOTHING}"))),
        Reached::No(No::NotAllowed | No::Failed) => cant(COULD_NOT),
    }
}

pub fn propose_route(ctx: &Ctx, args: ProposeRouteArgs) -> Result<Answer, ToolError> {
    let points = args
        .points
        .into_iter()
        .map(|p| BoxPoint {
            lat_deg: p.lat_deg,
            lon_deg: p.lon_deg,
            name: p.name,
        })
        .collect();
    let route = Proposal::Route {
        name: args.name,
        points,
    };
    propose(ctx, route, args.note.as_deref())
}

pub fn propose_marks(ctx: &Ctx, args: ProposeMarksArgs) -> Result<Answer, ToolError> {
    let marks = args
        .points
        .into_iter()
        .map(|p| BoxPoint {
            lat_deg: p.lat_deg,
            lon_deg: p.lon_deg,
            name: Some(p.name),
        })
        .collect();
    propose(ctx, Proposal::Marks { marks }, args.note.as_deref())
}

pub fn propose_follow(ctx: &Ctx, args: ProposeFollowArgs) -> Result<Answer, ToolError> {
    if !ctx.allow.routes {
        return Err(ToolError::NotAllowed(ROUTES_OFF));
    }
    let saved = ctx
        .saved
        .filter(|s| s.exists())
        .ok_or_else(|| ToolError::BadInput(NOTHING_SAVED.into()))?;
    let mut found = saved.read(|s| saved_route(s, &args.route))?;
    if found.len() > 1 {
        return Err(ToolError::BadInput(
            "More than one saved route has that name. Give its id, from routes.".into(),
        ));
    }
    let route = found
        .pop()
        .ok_or_else(|| ToolError::BadInput("No saved route has that name or id.".into()))?;
    propose(
        ctx,
        Proposal::Follow { route: route.id },
        args.note.as_deref(),
    )
}

#[derive(Serialize)]
struct Line {
    draft_id: Uuid,
    made_utc: Option<String>,
    age_min: Option<i64>,
    what: FromFiles,
    state: DraftState,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    saved_ids: Vec<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Serialize)]
struct Mine {
    source: &'static str,
    drafts: Vec<Line>,
    note: &'static str,
}

pub fn my_drafts(ctx: &Ctx) -> Result<Answer, ToolError> {
    let lines = ctx.dhruva.as_ref().map_or_else(Vec::new, |d| {
        DraftBox::at(d.own_dir, d.app.id).lines(&d.app.key_sha256, ctx.now)
    });
    text(&Mine {
        source: "The proposals of this app on this computer, as they are now.",
        drafts: lines
            .into_iter()
            .map(|l| Line {
                draft_id: l.id,
                made_utc: l.made.map(utc),
                age_min: l.made.map(|m| (ctx.now - m).num_minutes().max(0)),
                what: from_files(&l.what),
                state: l.state,
                saved_ids: l.saved,
                reason: l.why.as_deref().map(clean),
            })
            .collect(),
        note: NAVIGATION,
    })
}
