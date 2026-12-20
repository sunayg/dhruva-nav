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

//! WRECKS02: wrecks.

use super::obstrn::{poor_quapos, quapnt01, udwhaz03};
use super::{int, list, num, sounding};
use crate::{CellContext, S52Settings};
use dhruva_s57::{Feature, Prim};

/// Wrecks shallower than the safety contour in deeper water get the
/// isolated danger symbol (UDWHAZ03); others are drawn by their depth,
/// category and water level.
pub(super) fn wrecks02(f: &Feature, s: &S52Settings, ctx: &CellContext) -> Vec<String> {
    let valsou_m = num(f, "VALSOU");
    let watlev = int(f, "WATLEV");
    let catwrk = int(f, "CATWRK");
    let sndfrm02 = valsou_m.map(|v| sounding(f, v, s)).unwrap_or_default();
    let safe_clearance = safe_clearance(f);
    let udwhaz = if safe_clearance {
        Vec::new()
    } else {
        udwhaz03(f, wreck_depth(f), s, ctx)
    };
    let quapnt = quapnt01(f);
    let mut out = Vec::new();

    if f.prim == Prim::Point {
        if !udwhaz.is_empty() {
            out.extend(udwhaz);
            out.extend(quapnt);
        } else if let Some(v) = valsou_m {
            let symbol = if v < s.safety_m {
                "DANGER51"
            } else {
                "DANGER52"
            };
            out.push(format!("SY({symbol})"));
            out.push("TX('Wk',3,1,2,'15110',2,0,CHBLK,21)".to_string());
            if safe_clearance {
                out.push("SY(WRECKS07)".to_string());
            }
            out.extend(sndfrm02);
            out.extend(quapnt);
        } else {
            // S-52's order. OpenCPN draws nothing unless both CATWRK and
            // WATLEV are given; a wreck must not vanish, so the S-52
            // default (WRECKS05) is used instead.
            let symbol = match (catwrk, watlev) {
                (Some(1), Some(3)) => "WRECKS04",
                (Some(2), Some(3)) => "WRECKS05",
                (Some(4 | 5), _) => "WRECKS01",
                (_, Some(1 | 2 | 4 | 5)) => "WRECKS01",
                _ => "WRECKS05",
            };
            out.push(format!("SY({symbol})"));
            out.extend(quapnt);
        }
        return out;
    }

    let edge = if poor_quapos(f) {
        "LC(LOWACC41)"
    } else if !udwhaz.is_empty() {
        "LS(DOTT,2,CHBLK)"
    } else {
        match (valsou_m, watlev) {
            (Some(v), _) if v <= 20.0 => "LS(DOTT,2,CHBLK)",
            (Some(_), _) => "LS(DASH,2,CHBLK)",
            (None, Some(1 | 2)) => "LS(SOLD,2,CSTLN)",
            (None, Some(4)) => "LS(DASH,2,CSTLN)",
            (None, _) => "LS(DOTT,2,CSTLN)",
        }
    };
    out.push(edge.to_string());
    match valsou_m {
        Some(v) => {
            out.extend(udwhaz);
            out.extend(quapnt);
            if v <= 20.0 {
                out.extend(sndfrm02);
            }
        }
        None => {
            let fill = match watlev {
                Some(1 | 2) => "AC(CHBRN)",
                Some(4) => "AC(DEPIT)",
                _ => "AC(DEPVS)",
            };
            out.push(fill.to_string());
            out.extend(udwhaz);
            out.extend(quapnt);
        }
    }
    out
}

/// The depth WRECKS02 uses for a wreck: VALSOU, else a default from
/// CATWRK, else from WATLEV; `None` when unknown.
pub(super) fn wreck_depth(f: &Feature) -> Option<f64> {
    if let Some(v) = num(f, "VALSOU") {
        return Some(v);
    }
    // OpenCPN's DEPVAL01 always answers "unknown", so the defaults apply.
    match int(f, "CATWRK") {
        Some(1) => Some(20.0),
        Some(2) => Some(0.0),
        Some(4 | 5) => Some(-15.0),
        Some(_) => None,
        None => match int(f, "WATLEV") {
            None | Some(1 | 2 | 4 | 6) => Some(-15.0),
            Some(3) => Some(0.01),
            Some(5) => Some(0.0),
            Some(_) => None,
        },
    }
}

/// QUASOU 7: "least depth unknown, safe clearance at value shown". Such a
/// wreck is never an isolated danger.
pub(super) fn safe_clearance(f: &Feature) -> bool {
    list(f, "QUASOU").contains(&7)
}
