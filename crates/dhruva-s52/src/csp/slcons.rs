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

//! SLCONS03: shoreline constructions (piers, sea walls, breakwaters).

use super::int;
use super::obstrn::poor_quapos;
use dhruva_s57::{Feature, Prim};

/// A low-accuracy symbol or line style where QUAPOS says the position is
/// unreliable, else a line style by condition, category and water level.
///
/// S-57 puts QUAPOS on the edges; this reads the feature's QUAPOS, which
/// the builder sets per edge for line styles (see [`super::quapos`]). The
/// point symbol uses the feature's own QUAPOS. OpenCPN draws no line for a
/// QUAPOS outside 2..=9; here such a line gets its normal style.
pub(super) fn slcons03(f: &Feature) -> Vec<String> {
    let mut out = Vec::new();
    if f.prim == Prim::Point {
        if poor_quapos(f) {
            out.push("SY(LOWACC01)".to_string());
        }
        return out;
    }
    // Not in S-52 3.4 but drawn by later libraries, as OpenCPN does.
    if f.prim == Prim::Area {
        out.push("AP(CROSSX01)".to_string());
    }
    let line = if poor_quapos(f) {
        "LC(LOWACC01)"
    } else if matches!(int(f, "CONDTN"), Some(1 | 2)) {
        // Under construction or ruined.
        "LS(DASH,1,CSTLN)"
    } else if matches!(int(f, "CATSLC"), Some(6 | 15 | 16)) {
        // Wharves.
        "LS(SOLD,4,CSTLN)"
    } else {
        match int(f, "WATLEV") {
            Some(3 | 4) => "LS(DASH,2,CSTLN)",
            _ => "LS(SOLD,2,CSTLN)",
        }
    };
    out.push(line.to_string());
    out
}
