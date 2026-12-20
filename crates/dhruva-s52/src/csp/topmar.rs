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

//! TOPMAR01: topmarks, drawn sloping on a floating platform (a buoy, light
//! float or light vessel) and upright on anything else.

use super::int;
use crate::CellContext;
use dhruva_core::Bounds;
use dhruva_s57::{Feature, Geometry, Prim};

/// The topmark symbol for TOPSHP; a question mark without TOPSHP, as in
/// OpenCPN.
pub(super) fn topmar01(f: &Feature, ctx: &CellContext) -> Vec<String> {
    let Some(topshp) = int(f, "TOPSHP") else {
        return vec![super::QUESTION_MARK.to_string()];
    };
    let symbol = if on_floating_platform(f, ctx) {
        match topshp {
            1 | 24 | 29 => "TOPMAR02",
            2 | 25 => "TOPMAR04",
            3 | 18 | 26 | 32 => "TOPMAR10",
            4 => "TOPMAR12",
            5 | 19 | 21 => "TOPMAR13",
            6 | 12 | 20 | 22 | 23 | 31 => "TOPMAR14",
            7 => "TOPMAR65",
            8 | 27 | 30 => "TOPMAR17",
            9 => "TOPMAR16",
            10 => "TOPMAR08",
            11 => "TOPMAR07",
            13 => "TOPMAR05",
            14 => "TOPMAR06",
            28 => "TOPMAR18",
            _ => "TMARDEF2",
        }
    } else {
        match topshp {
            1 | 24 | 29 => "TOPMAR22",
            2 | 25 => "TOPMAR24",
            3 | 18 | 26 | 32 => "TOPMAR30",
            4 => "TOPMAR32",
            5 | 19 | 21 => "TOPMAR33",
            6 | 20 | 22 | 23 => "TOPMAR34",
            7 => "TOPMAR85",
            8 | 27 | 30 => "TOPMAR86",
            9 => "TOPMAR36",
            10 => "TOPMAR28",
            11 => "TOPMAR27",
            // OpenCPN uses the floating symbol here.
            12 | 31 => "TOPMAR14",
            13 => "TOPMAR25",
            14 => "TOPMAR26",
            15 => "TOPMAR88",
            16 => "TOPMAR87",
            28 => "TOPMAR89",
            _ => "TMARDEF1",
        }
    };
    vec![format!("SY({symbol})")]
}

/// Whether a buoy, light float or light vessel stands at exactly the
/// topmark's position (OpenCPN's floating ATON list and `_atPtPos`).
fn on_floating_platform(f: &Feature, ctx: &CellContext) -> bool {
    let Geometry::Point(p) = f.geometry else {
        return false;
    };
    let b = Bounds {
        south: p.lat,
        west: p.lon,
        north: p.lat,
        east: p.lon,
    };
    ctx.features_in(&b).into_iter().any(|o| {
        o.prim == Prim::Point
            && matches!(o.geometry, Geometry::Point(q) if q == p)
            && floating_class(&o.class)
    })
}

fn floating_class(class: &str) -> bool {
    class == "LITFLT"
        || class == "LITVES"
        || class
            .get(..3)
            .is_some_and(|c| c.eq_ignore_ascii_case("BOY"))
}
