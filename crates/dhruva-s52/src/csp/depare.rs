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

//! DEPARE01 (also called as DEPARE02): depth areas and dredged areas.

use super::num;
use crate::S52Settings;
use dhruva_s57::Feature;

/// A CM93 area that covers and uncovers (`dries`) has the drying colour,
/// whatever depths it gives. Other depth areas are coloured by the
/// mariner's shallow, safety and deep contours. Dredged areas get the same colour plus a pattern and a dashed
/// edge.
pub(super) fn depare01(f: &Feature, s: &S52Settings, dries: bool) -> Vec<String> {
    if dries {
        return vec!["AC(DEPIT)".to_string()];
    }
    let drval1 = num(f, "DRVAL1");
    let d1 = drval1.unwrap_or(-1.0);
    // DRVAL2 is always taken as deeper than DRVAL1, even in bad charts.
    let d2 = num(f, "DRVAL2").filter(|d2| *d2 > d1).unwrap_or(d1 + 0.01);
    let mut colour = seabed01(d1, d2, s);
    let mut out = Vec::new();
    if f.class == "DRGARE" {
        if drval1.is_none() {
            colour = "DEPMD";
        }
        out.push(format!("AC({colour})"));
        out.push("AP(DRGARE01)".to_string());
        out.push("LS(DASH,1,CHGRF)".to_string());
    } else {
        out.push(format!("AC({colour})"));
    }
    out
}

/// SEABED01: the colour of a seabed area from its depth range, with four
/// shades (OpenCPN's default; the two-shade option and the shallow pattern
/// are not offered).
pub(super) fn seabed01(drval1_m: f64, drval2_m: f64, s: &S52Settings) -> &'static str {
    let above = |c: f64| drval1_m >= c && drval2_m > c;
    let mut colour = "DEPIT";
    if drval1_m >= 0.0 && drval2_m > 0.0 {
        colour = "DEPVS";
    }
    if above(s.shallow_m) {
        colour = "DEPMS";
    }
    if above(s.safety_m) {
        colour = "DEPMD";
    }
    if above(s.deep_m) {
        colour = "DEPDW";
    }
    colour
}
