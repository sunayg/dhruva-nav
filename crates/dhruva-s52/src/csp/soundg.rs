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

//! SOUNDG02 and SNDFRM02: soundings drawn as digit symbols.

use super::{int, list};
use crate::S52Settings;
use dhruva_s57::{Feature, Geometry};

/// SOUNDG02 for a feature holding one sounding.
///
/// A SOUNDG feature holds many soundings, and each needs its digits at its
/// own position, which one instruction list cannot give. OpenCPN splits
/// the feature into points (`MP()`) and runs SNDFRM02 on each. Here the
/// draw-list builder does the same: it calls [`sounding`] for each
/// sounding of a [`Geometry::Soundings`]. This procedure only draws a
/// feature with exactly one sounding; for any other it gives a
/// question-mark symbol so the omission shows.
pub(super) fn soundg02(f: &Feature, s: &S52Settings) -> Vec<String> {
    match &f.geometry {
        Geometry::Soundings(v) if v.len() == 1 => sounding(f, v[0].1, s),
        _ => {
            log::debug!("SOUNDG02 on a feature without exactly one sounding");
            vec![super::QUESTION_MARK.to_string()]
        }
    }
}

/// SNDFRM02: the digit symbols for one sounding of `depth_m` metres,
/// using the sounding attributes of `f` (TECSOU, QUASOU, STATUS, QUAPOS).
/// Soundings at or above the safety depth (`s.safety_m`) use the bold
/// `SOUNDS` symbols, deeper ones the `SOUNDG` symbols. Empty for a NaN
/// depth.
pub fn sounding(f: &Feature, depth_m: f64, s: &S52Settings) -> Vec<String> {
    if depth_m.is_nan() {
        return Vec::new();
    }
    // A bogus value from the chart is shown as such.
    let mut depth = if depth_m > 40000.0 {
        99999.0
    } else if depth_m < -1000.0 {
        0.0
    } else {
        depth_m
    };
    let prefix = if depth <= s.safety_m {
        "SOUNDS"
    } else {
        "SOUNDG"
    };
    // OpenCPN's fix for rounding errors.
    depth += if depth > 0.0 { 0.01 } else { -0.01 };
    let leading = depth.abs().trunc();

    let mut out = Vec::new();
    let mut sy = |kind: &str, digit: f64| {
        // Every digit is 0..=9 by construction; clamp so a name never grows.
        let d = (digit as i64).clamp(0, 9);
        out.push(format!("SY({prefix}{kind}{d})"));
    };
    let flag = |out: &mut Vec<String>, kind: &str| out.push(format!("SY({prefix}{kind})"));

    let mut head = Vec::new();
    if list(f, "TECSOU").contains(&6) {
        flag(&mut head, "B1");
    }
    let quasou = list(f, "QUASOU");
    let status = list(f, "STATUS");
    let poor_quasou = quasou.iter().any(|q| matches!(q, 3 | 4 | 5 | 8 | 9));
    let poor_quapos = int(f, "QUAPOS").is_some_and(|q| (2..10).contains(&q));
    if poor_quasou || status.contains(&18) || poor_quapos {
        flag(&mut head, "C2");
    }

    if depth.abs() < 10.0 {
        // Can be above water (negative).
        let fraction = ((depth.abs() - leading) * 10.0).trunc();
        sy("1", leading);
        if fraction > 0.0 {
            sy("5", fraction);
        }
        if depth < 0.0 {
            sy("A", 1.0);
        }
    } else if depth.abs() < 31.0 && (depth.abs() - leading) != 0.0 {
        let fraction = (depth.abs() - leading) * 10.0;
        if leading >= 10.0 {
            sy("2", (leading / 10.0).trunc());
        }
        let first = (leading / 10.0).floor();
        sy("1", (leading - first * 10.0).floor());
        if fraction.trunc() > 0.0 {
            sy("5", fraction);
        }
        if depth < 0.0 {
            sy("A", 1.0);
        }
    } else if depth.abs() < 100.0 {
        let first = (leading / 10.0).floor();
        let second = (leading - first * 10.0).floor();
        if depth < 0.0 {
            sy("2", first);
            sy("1", second);
            sy("A", 1.0);
        } else {
            sy("1", first);
            sy("0", second);
        }
    } else if depth < 1000.0 {
        let first = (leading / 100.0).floor();
        let second = ((leading - first * 100.0) / 10.0).floor();
        let third = (leading - first * 100.0 - second * 10.0).floor();
        sy("2", first);
        sy("1", second);
        sy("0", third);
    } else if depth < 10000.0 {
        let first = (leading / 1000.0).floor();
        let second = ((leading - first * 1000.0) / 100.0).floor();
        let third = ((leading - first * 1000.0 - second * 100.0) / 10.0).floor();
        let last = (leading - first * 1000.0 - second * 100.0 - third * 10.0).floor();
        sy("2", first);
        sy("1", second);
        sy("0", third);
        sy("4", last);
    } else {
        let first = (leading / 10000.0).floor();
        let second = ((leading - first * 10000.0) / 1000.0).floor();
        let third = ((leading - first * 10000.0 - second * 1000.0) / 100.0).floor();
        let fourth = ((leading - first * 10000.0 - second * 1000.0 - third * 100.0) / 10.0).floor();
        let last =
            (leading - first * 10000.0 - second * 1000.0 - third * 100.0 - fourth * 10.0).floor();
        sy("3", first);
        sy("2", second);
        sy("1", third);
        sy("0", fourth);
        sy("4", last);
    }
    head.extend(out);
    head
}
