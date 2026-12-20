// SPDX-License-Identifier: GPL-3.0-or-later
//
// Ported from OpenCPN s52cnsy.cpp (libs/s52plib/src/s52cnsy.cpp, commit
// 2a3f08c2e29ae7a4675183465decad0000534ece), which carries this notice:
//
//   Project:  OpenCPN
//   Purpose:  S52 Conditional Symbology Library
//   Author:   David Register, Sylvain Duclos
//
//   Copyright (C) 2010 by David S. Register
//   Copyright (C) 2000-2001  Sylvain Duclos
//
//   This program is free software; you can redistribute it and/or modify
//   it under the terms of the GNU General Public License as published by
//   the Free Software Foundation; either version 2 of the License, or
//   (at your option) any later version.

//! RESTRN01 (with its sub-procedure RESCSP01) and RESARE02: the symbol
//! for the most significant restriction of an area.
//!
//! RESTRN values are ranked: entry prohibited or restricted, or an area
//! to be avoided (7, 8, 14); anchoring (1, 2); fishing or trawling (3..=6);
//! other restrictions such as dredging, diving or wake (9..=13).

use super::{has, list};
use dhruva_s57::Feature;

/// RESTRN: entry prohibited or restricted, or an IMO area to be avoided.
const ENTRY: &[i64] = &[7, 8, 14];
/// RESTRN: anchoring prohibited or restricted.
const ANCHORING: &[i64] = &[1, 2];
/// RESTRN: fishing or trawling prohibited or restricted.
const FISHING: &[i64] = &[3, 4, 5, 6];
/// RESTRN: anchoring, fishing or trawling.
const ANCHORING_OR_FISHING: &[i64] = &[1, 2, 3, 4, 5, 6];
/// RESTRN: dredging, diving, no wake and the like.
const OTHER: &[i64] = &[9, 10, 11, 12, 13];
/// CATREA values that make an area more significant (military, nature,
/// and the like): OpenCPN's first CATREA set.
const CATREA_A: &[i64] = &[1, 8, 9, 12, 14, 19, 21, 25];
/// OpenCPN's second CATREA set (reserves, sanctuaries and the like).
const CATREA_B: &[i64] = &[4, 5, 6, 7, 10, 18, 20, 22, 23, 24];

/// The plain-boundary edge of a restricted area. OpenCPN draws LC(…)
/// edges when symbolized boundaries are on; `portray` uses the plain
/// boundaries table, so the plain edge is used here.
const EDGE: &str = "LS(DASH,2,CHMGD)";

fn any(values: &[i64], of: &[i64]) -> bool {
    values.iter().any(|v| of.contains(v))
}

/// RESTRN01: RESCSP01's symbol when the feature has RESTRN, else nothing.
pub(super) fn restrn01(f: &Feature) -> Vec<String> {
    if has(f, "RESTRN") {
        vec![format!("SY({})", rescsp01(&list(f, "RESTRN")))]
    } else {
        Vec::new()
    }
}

/// RESCSP01: the symbol for a RESTRN list.
fn rescsp01(restrn: &[i64]) -> &'static str {
    if any(restrn, ENTRY) {
        if any(restrn, ANCHORING_OR_FISHING) {
            "ENTRES61"
        } else if any(restrn, OTHER) {
            "ENTRES71"
        } else {
            "ENTRES51"
        }
    } else if any(restrn, ANCHORING) {
        if any(restrn, FISHING) {
            "ACHRES61"
        } else if any(restrn, OTHER) {
            "ACHRES71"
        } else {
            "ACHRES51"
        }
    } else if any(restrn, FISHING) {
        if any(restrn, OTHER) {
            "FSHRES71"
        } else {
            "FSHRES51"
        }
    } else if any(restrn, OTHER) {
        "INFARE51"
    } else {
        "RSRDEF51"
    }
}

/// RESARE02: the edge and the symbol of a restricted area, from RESTRN
/// and the area's categories (CATREA).
///
/// OpenCPN also emits `OP(6---)` (display priority 6) for entry,
/// anchoring and fishing restrictions. The instruction list has no form
/// for that, so the lookup's own priority applies.
pub(super) fn resare02(f: &Feature) -> Vec<String> {
    let catrea = list(f, "CATREA");
    let cat_a = any(&catrea, CATREA_A);
    let cat_b = any(&catrea, CATREA_B);
    let symbol = if has(f, "RESTRN") {
        let restrn = list(f, "RESTRN");
        if any(&restrn, ENTRY) {
            if any(&restrn, ANCHORING_OR_FISHING) || cat_a {
                "ENTRES61"
            } else if any(&restrn, OTHER) || cat_b {
                "ENTRES71"
            } else {
                "ENTRES51"
            }
        } else if any(&restrn, ANCHORING) {
            if any(&restrn, FISHING) || cat_a {
                "ACHRES61"
            } else if any(&restrn, OTHER) || cat_b {
                "ACHRES71"
            } else {
                // OpenCPN's choice; RESCSP01 gives ACHRES51 here.
                "RESTRN51"
            }
        } else if any(&restrn, FISHING) {
            // A first-set CATREA outranks the other restrictions.
            if !cat_a && (any(&restrn, OTHER) || cat_b) {
                "FSHRES71"
            } else {
                "FSHRES51"
            }
        } else if any(&restrn, OTHER) {
            "INFARE51"
        } else {
            "RSRDEF51"
        }
    } else if cat_a {
        if cat_b { "CTYARE71" } else { "CTYARE51" }
    } else if cat_b {
        "INFARE51"
    } else {
        "RSRDEF51"
    };
    vec![EDGE.to_string(), format!("SY({symbol})")]
}
