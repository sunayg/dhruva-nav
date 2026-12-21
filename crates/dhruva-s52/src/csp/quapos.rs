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

//! QUAPOS01 (positional accuracy of coastlines and land), with QUALIN01
//! for lines. Points go to QUAPNT01, shared with OBSTRN04.
//!
//! S-57 puts QUAPOS on the spatial records, edge by edge. This reads the
//! feature's QUAPOS: the draw-list builder portrays a feature's lines once
//! per edge QUAPOS value, with that value set (ruling R10).

use super::obstrn::{poor_quapos, quapnt01};
use super::{int, push};
use dhruva_s57::{Feature, Prim};

/// QUAPOS01: QUALIN01 for lines, QUAPNT01 otherwise.
pub(super) fn quapos01(f: &Feature) -> Vec<String> {
    match f.prim {
        Prim::Line => qualin01(f),
        _ => quapnt01(f),
    }
}

/// QUALIN01: the low-accuracy line for QUAPOS 2..=9, else the coastline
/// (with a radar-conspicuous band on COALNE when CONRAD is 1).
///
/// OpenCPN draws nothing for a QUAPOS outside 2..=9 (1, surveyed, say);
/// here such a line gets its normal style, so a coastline never vanishes.
pub(super) fn qualin01(f: &Feature) -> Vec<String> {
    let items = if poor_quapos(f) {
        "LC(LOWACC21)"
    } else if f.class == "COALNE" && int(f, "CONRAD") == Some(1) {
        "LS(SOLD,3,CHMGF);LS(SOLD,1,CSTLN)"
    } else {
        "LS(SOLD,1,CSTLN)"
    };
    let mut out = Vec::new();
    push(&mut out, items);
    out
}
