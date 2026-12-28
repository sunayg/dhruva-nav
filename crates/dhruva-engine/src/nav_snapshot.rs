// SPDX-License-Identifier: GPL-3.0-or-later

//! Position and alarm state in one copy ([`Engine::nav_snapshot`]), so the
//! values belong to the same moment and a reader takes `core` only once.
//!
//! [`Engine::nav_snapshot`]: crate::Engine::nav_snapshot

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::anchor::{AnchorConfig, AnchorState};
use crate::follow::FollowStatus;
use crate::mob::MobState;
use crate::motion::Motion;
use crate::position::PositionFix;

/// The route being followed, without its points.
#[derive(Debug, Clone, PartialEq)]
pub struct FollowedRoute {
    pub id: Uuid,
    pub name: String,
    pub points: usize,
    /// `None` until the first usable fix.
    pub status: Option<FollowStatus>,
}

/// What the engine knew at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct NavSnapshot {
    pub taken: DateTime<Utc>,
    /// False: the safety file is not read yet, so the alarm state may be
    /// incomplete.
    pub safety_open: bool,
    pub fix: Option<PositionFix>,
    /// Seconds since the fix was received (not its own time), never below 0.
    /// A clock set back does not make it smaller.
    pub fix_age_s: Option<i64>,
    /// The smoothed speed and course on display.
    pub shown: Motion,
    pub following: Option<FollowedRoute>,
    pub anchor: AnchorState,
    pub anchor_config: Option<AnchorConfig>,
    /// The saved anchor watch could not be restored.
    pub anchor_error: Option<String>,
    pub mob: MobState,
    /// The saved MOB could not be restored.
    pub mob_error: Option<String>,
}
