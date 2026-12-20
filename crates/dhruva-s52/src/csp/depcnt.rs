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

//! DEPCNT02: depth contours, and the edges of depth areas drawn as lines.

use super::{int, num};
use crate::{CellContext, S52Settings};
use dhruva_s57::{Feature, Prim};

/// The safety contour is drawn bold in DEPSC, other contours thin in
/// DEPCN. Contours of low positional accuracy (QUAPOS 2..=9) are dashed.
///
/// The safety contour is the one at the mariner's safety depth, or else
/// the cell's next deeper contour ([`CellContext::safety_contour_m`]).
pub(super) fn depcnt02(f: &Feature, s: &S52Settings, ctx: &CellContext) -> Vec<String> {
    let safe = is_safety_contour(f, s, ctx);
    // OpenCPN first looks up SAFECN / SAFECD in the library; OpenCPN's
    // chartsymbols.xml has neither, so its defaults are used here.
    let poor = int(f, "QUAPOS").is_some_and(|q| (2..10).contains(&q));
    let line = match (poor, safe) {
        (true, true) => "LS(DASH,2,DEPSC)",
        (true, false) => "LS(DASH,1,DEPCN)",
        (false, true) => "LS(SOLD,2,DEPSC)",
        (false, false) => "LS(SOLD,1,DEPCN)",
    };
    vec![line.to_string()]
}

/// Whether `f` (a DEPCNT, or a DEPARE drawn as a line) is the safety
/// contour. OpenCPN then moves it to the DISPLAYBASE category (see
/// [`super::promoted_to_base`]).
pub(super) fn is_safety_contour(f: &Feature, s: &S52Settings, ctx: &CellContext) -> bool {
    let safety = s.safety_m;
    let next_safe = ctx.safety_contour_m(s);
    let is_next_safe = |v: f64| next_safe.is_some_and(|n| (v - n).abs() < 1e-4);
    if f.class == "DEPARE" && f.prim == Prim::Line {
        let drval1 = num(f, "DRVAL1").unwrap_or(0.0);
        let drval2 = num(f, "DRVAL2").unwrap_or(drval1);
        if drval1 <= safety {
            drval2 >= safety
        } else {
            is_next_safe(drval1)
        }
    } else {
        let valdco = num(f, "VALDCO").unwrap_or(0.0);
        valdco == safety || is_next_safe(valdco)
    }
}
