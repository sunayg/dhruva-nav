// SPDX-License-Identifier: GPL-3.0-or-later

//! A route's chart check in words: one wording for the MCP server's tools
//! and for drafts.

use dhruva_core::M_PER_NM;
use dhruva_plugin_protocol::{SegmentClass, SegmentResult};

use crate::plugins::chart_query::BASE_MAP_BERTH_MIN_M;

/// What the check was asked, to word its findings.
#[derive(Debug, Clone, Copy)]
pub struct Asked {
    pub min_depth_m: f64,
    pub clearance_m: f64,
}

impl Asked {
    /// What one leg, and several, do to get this result; none for clear.
    /// With a clearance a leg need not cross what it is faulted for.
    pub fn fault(self, class: SegmentClass, base_map_only: bool) -> Option<(String, String)> {
        let near = |within: &str, what: &str| {
            (
                format!("crosses or comes within {within} of {what}"),
                format!("cross or come within {within} of {what}"),
            )
        };
        let clearance = format!("{} m", as_used(self.clearance_m));
        let close = self.clearance_m > 0.0;
        let water = format!(
            "a danger or water shallower than {} m",
            as_used(self.min_depth_m)
        );
        Some(match class {
            // The base map is coarse: the engine keeps well off its land.
            SegmentClass::Land if base_map_only => {
                let berth = if self.clearance_m > BASE_MAP_BERTH_MIN_M {
                    clearance
                } else {
                    format!("{} nm", BASE_MAP_BERTH_MIN_M / M_PER_NM)
                };
                near(&berth, "land on the coarse base map")
            }
            SegmentClass::Land if close => near(&clearance, "land"),
            SegmentClass::Land => ("crosses land".into(), "cross land".into()),
            SegmentClass::Shallow if close => near(&clearance, &water),
            SegmentClass::Shallow => (format!("has {water}"), format!("have {water}")),
            SegmentClass::Unknown if close => near(&clearance, "water with no chart depths"),
            SegmentClass::Unknown => (
                "has water with no chart depths".into(),
                "have water with no chart depths".into(),
            ),
            SegmentClass::Clear => return None,
        })
    }
}

/// Every kind of fault in a check, one sentence each, naming at most
/// `max_named` legs. Worst first: charted land, base-map land, shallow, no
/// depths. Empty: all legs are clear.
pub fn findings(results: &[SegmentResult], asked: Asked, max_named: usize) -> Vec<String> {
    // Charted land and the base map's are worded apart.
    [
        (SegmentClass::Land, Some(false)),
        (SegmentClass::Land, Some(true)),
        (SegmentClass::Shallow, None),
        (SegmentClass::Unknown, None),
    ]
    .into_iter()
    .filter_map(|(class, base)| {
        let legs: Vec<usize> = results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.class == class && base.is_none_or(|b| r.base_map_only == b))
            .map(|(i, _)| i + 1)
            .collect();
        let (one, many) = asked.fault(class, base == Some(true))?;
        (!legs.is_empty()).then(|| sentence(&legs, &one, &many, max_named))
    })
    .collect()
}

/// What is said when nothing was found and no chart folder is missing.
pub fn all_clear(asked: Asked) -> String {
    format!(
        "All legs are clear of land, dangers and water shallower than {} m on the charts read.",
        as_used(asked.min_depth_m)
    )
}

/// "Leg 3 crosses land." or "Legs 1 and 3 cross land."
fn sentence(legs: &[usize], one: &str, many: &str, max_named: usize) -> String {
    if let [leg] = legs {
        return format!("Leg {leg} {one}.");
    }
    let mut names: Vec<String> = legs.iter().take(max_named).map(usize::to_string).collect();
    let rest = legs.len() - names.len();
    if rest > 0 {
        names.push(format!("{rest} more"));
    }
    let last = names.pop().unwrap_or_default();
    format!("Legs {} and {last} {many}.", names.join(", "))
}

/// A depth or distance asked for, in metres, as it was used: up to 4
/// decimals, at least 1.
fn as_used(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0');
    if text.ends_with('.') {
        format!("{text}0")
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASKED: Asked = Asked {
        min_depth_m: 5.0,
        clearance_m: 0.0,
    };

    fn leg(class: SegmentClass) -> SegmentResult {
        SegmentResult {
            class,
            first_fail: None,
            base_map_only: false,
        }
    }

    #[test]
    fn every_kind_is_told_worst_first() {
        use SegmentClass::*;
        let mut legs = [Shallow, Shallow, Land, Unknown, Clear].map(leg).to_vec();
        assert_eq!(
            findings(&legs, ASKED, 10),
            [
                "Leg 3 crosses land.",
                "Legs 1 and 2 have a danger or water shallower than 5.0 m.",
                "Leg 4 has water with no chart depths.",
            ]
        );
        // Land on the base map comes after charted land, in its own words.
        legs[0] = SegmentResult {
            base_map_only: true,
            ..leg(Land)
        };
        assert_eq!(
            findings(&legs, ASKED, 10)[..2],
            [
                "Leg 3 crosses land.",
                "Leg 1 crosses or comes within 2 nm of land on the coarse base map.",
            ]
        );
    }

    #[test]
    fn many_legs_are_cut_with_a_count() {
        let legs = vec![leg(SegmentClass::Land); 10];
        assert_eq!(
            findings(&legs, ASKED, 3),
            ["Legs 1, 2, 3 and 7 more cross land."]
        );
    }

    #[test]
    fn all_clear_is_empty() {
        let legs = vec![leg(SegmentClass::Clear); 3];
        assert!(findings(&legs, ASKED, 10).is_empty());
        assert!(findings(&[], ASKED, 10).is_empty());
    }
}
