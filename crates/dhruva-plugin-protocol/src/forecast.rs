// SPDX-License-Identifier: Apache-2.0 OR MIT
//! `forecasts` (WIT interface `forecasts`, events `forecast-events`): one
//! plugin asks for a forecast, others offer to get it. The types, their
//! limits and the rules, which the engine and the test kit both apply.

use crate::bounds::{MAX_ARGS, MAX_OFFER_ITEMS, capped_vec};
use crate::msg::{CommandInfo, Value};
use crate::{Bbox, check_job_args};
use crate::{FieldQuantity, MAX_ARG_TEXT_BYTES, MAX_PANEL_TIME_MS, MIN_PANEL_TIME_MS};
use serde::{Deserialize, Serialize};

/// Offers one supplier may answer with.
pub const MAX_FORECAST_OFFERS: usize = 8;
/// Offers an asker is sent, from all suppliers together.
pub const MAX_FORECAST_LISTED: usize = 32;
/// Quantities one ask may name.
pub const MAX_FORECAST_QUANTITIES: usize = 8;
/// Characters of an offer's title.
pub const MAX_FORECAST_TITLE_CHARS: usize = 60;
/// Characters of an offer's line about itself.
pub const MAX_FORECAST_ABOUT_CHARS: usize = 120;
/// Size on the wire of one supplier's whole answer.
pub const MAX_FORECAST_ANSWER_BYTES: usize = 64 * 1024;

/// What is wanted (WIT `forecasts.want`). `area.west_deg` above
/// `area.east_deg`: the area crosses 180 degrees.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastWant {
    pub area: Bbox,
    pub from_ms: i64,
    pub to_ms: i64,
    // The decoder lets a few more through, so the engine says so itself.
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_OFFER_ITEMS>")]
    pub quantities: Vec<FieldQuantity>,
}

/// A supplier's offer (WIT `forecasts.offer`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastOffer {
    pub title: String,
    pub about: String,
    pub ends_ms: i64,
    pub size_bytes: u64,
    /// The supplier's job that gets it.
    pub job: String,
    #[serde(deserialize_with = "capped_vec::<_, _, MAX_ARGS>")]
    pub args: Vec<(String, Value)>,
}

/// An offer as the asker sees it (WIT `forecast-events.offered`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForecastOffered {
    /// Made by the engine.
    pub id: String,
    pub title: String,
    pub about: String,
    pub ends_ms: i64,
    pub size_bytes: u64,
    /// The supplier's display name.
    pub supplier: String,
}

/// Events of the interface `forecast-events`, delivered through the optional
/// export `forecast-guest` (a [`crate::Call::ForecastEvent`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ForecastEvent {
    /// To a supplier.
    Asked {
        ask: u64,
        want: ForecastWant,
    },
    /// To the asker.
    Offers {
        ask: u64,
        /// The network is metered now.
        metered: bool,
        /// Suppliers asked, still running, that did not answer in time.
        unanswered: u32,
        #[serde(deserialize_with = "capped_vec::<_, _, MAX_FORECAST_LISTED>")]
        offers: Vec<ForecastOffered>,
    },
    Progress {
        fraction: Option<f32>,
        text: String,
    },
    Done,
    Stopped,
    Failed(String),
}

fn in_years(ms: i64) -> bool {
    (MIN_PANEL_TIME_MS..=MAX_PANEL_TIME_MS).contains(&ms)
}

/// The rules of a `want`: finite numbers on the globe, south below north,
/// west not equal to east (above it: across 180 degrees), `from` below `to`,
/// both in 1970 to 9999, and 1 to 8 quantities, none twice.
pub fn check_forecast_want(w: &ForecastWant) -> Result<(), String> {
    let a = &w.area;
    if ![a.south_deg, a.west_deg, a.north_deg, a.east_deg]
        .iter()
        .all(|x| x.is_finite())
    {
        return Err("the area is not a number".into());
    }
    if a.south_deg.abs() > 90.0
        || a.north_deg.abs() > 90.0
        || a.west_deg.abs() > 180.0
        || a.east_deg.abs() > 180.0
    {
        return Err("the area is off the globe".into());
    }
    if a.south_deg >= a.north_deg || a.west_deg == a.east_deg {
        return Err("the area is empty".into());
    }
    if !in_years(w.from_ms) || !in_years(w.to_ms) {
        return Err("a time is outside 1970 to 9999".into());
    }
    if w.from_ms >= w.to_ms {
        return Err("from-ms is not before to-ms".into());
    }
    let q = &w.quantities;
    if q.is_empty() || q.len() > MAX_FORECAST_QUANTITIES {
        return Err(format!("1 to {MAX_FORECAST_QUANTITIES} quantities"));
    }
    if q.iter().enumerate().any(|(i, x)| q[..i].contains(x)) {
        return Err("a quantity is named twice".into());
    }
    Ok(())
}

/// The rules of one answer, against the commands the supplier offers. A title
/// and an `about` may hold control characters (the engine makes them spaces),
/// but a title needs something to read.
pub fn check_forecast_offers(
    offers: &[ForecastOffer],
    commands: &[CommandInfo],
) -> Result<(), String> {
    if offers.len() > MAX_FORECAST_OFFERS {
        return Err(format!("at most {MAX_FORECAST_OFFERS} offers"));
    }
    for o in offers {
        if o.title.chars().all(|c| c.is_control() || c.is_whitespace()) {
            return Err("an offer has no title".into());
        }
        if o.title.trim().chars().count() > MAX_FORECAST_TITLE_CHARS {
            return Err(format!(
                "a title is at most {MAX_FORECAST_TITLE_CHARS} characters"
            ));
        }
        if o.about.trim().chars().count() > MAX_FORECAST_ABOUT_CHARS {
            return Err(format!(
                "an about line is at most {MAX_FORECAST_ABOUT_CHARS} characters"
            ));
        }
        if !in_years(o.ends_ms) {
            return Err("ends-ms is outside 1970 to 9999".into());
        }
        let job = commands
            .iter()
            .find(|c| c.name == o.job && c.is_job)
            .ok_or("an offer's job is not one of the jobs offered")?;
        check_job_args(&o.args, job.takes_position)?;
    }
    // Held for the asker, so the whole answer is bounded too (a single
    // argument may be [`MAX_ARG_TEXT_BYTES`]).
    const { assert!(MAX_FORECAST_ANSWER_BYTES > MAX_ARG_TEXT_BYTES) };
    let size = postcard::experimental::serialized_size(offers).unwrap_or(usize::MAX);
    if size > MAX_FORECAST_ANSWER_BYTES {
        return Err("the offers are too large".into());
    }
    Ok(())
}
