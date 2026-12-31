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

//! S-52 conditional symbology procedures (CSPs): the parts of the
//! presentation that depend on more than an attribute match, such as the
//! mariner's depths or the features around a danger.
//!
//! Each procedure returns instruction strings in the syntax
//! [`crate::instruction::parse`] reads. Attribute values are read
//! leniently: a missing, blank, non-numeric or non-finite value counts as
//! absent, and list items that are not numbers are skipped.

mod depare;
mod depcnt;
mod lights;
mod obstrn;
mod quapos;
mod restrn;
mod slcons;
mod soundg;
mod topmar;
mod wrecks;

use crate::{CellContext, S52Settings};
use dhruva_s57::{Feature, Prim};

pub use lights::light_description;
pub use soundg::sounding;

/// The procedure names [`conditional`] knows. The first group is what
/// OpenCPN's `chartsymbols.xml` calls; the second are the names the S-52
/// 4.0 library gives the same procedures, mapped to the same ports; the
/// third are sub-procedures OpenCPN also lets a lookup call by name.
pub const PROCEDURES: &[&str] = &[
    "DEPARE01", "DEPARE02", "DEPCNT02", "SOUNDG02", "OBSTRN04", "WRECKS02", "LIGHTS05", "SLCONS03",
    "QUAPOS01", "RESTRN01", "RESARE02", "TOPMAR01", "DATCVR01", "SYMINS01", "OBSTRN07", "WRECKS05",
    "LIGHTS06", "QUALIN01", "QUAPNT01",
];

const QUESTION_MARK: &str = "SY(QUESMRK1)";

/// The instruction strings for conditional symbology procedure `name`.
/// An unknown procedure gives a question-mark symbol.
pub fn conditional(name: &str, f: &Feature, s: &S52Settings, ctx: &CellContext) -> Vec<String> {
    match name {
        // OpenCPN maps DEPARE02 to DEPARE01.
        "DEPARE01" | "DEPARE02" => depare::depare01(f, s, ctx.is_cm93_drying_flat(f)),
        "DEPCNT02" => depcnt::depcnt02(f, s, ctx),
        "SOUNDG02" => soundg::soundg02(f, s),
        "OBSTRN04" | "OBSTRN07" => obstrn::obstrn04(f, s, ctx),
        "WRECKS02" | "WRECKS05" => wrecks::wrecks02(f, s, ctx),
        // OpenCPN's LIGHTS05 calls LIGHTS06.
        "LIGHTS05" | "LIGHTS06" => lights::lights06(f),
        "SLCONS03" => slcons::slcons03(f),
        "QUAPOS01" => quapos::quapos01(f),
        "QUALIN01" => quapos::qualin01(f),
        "QUAPNT01" => obstrn::quapnt01(f),
        "RESTRN01" => restrn::restrn01(f),
        "RESARE02" => restrn::resare02(f),
        "TOPMAR01" => topmar::topmar01(f, ctx),
        // Coverage limits and SYMINS instructions: OpenCPN draws LC(HODATA01)
        // and the SYMINS text; Dhruva draws nothing for them yet.
        "DATCVR01" | "SYMINS01" => {
            log::debug!("{name} draws nothing");
            Vec::new()
        }
        _ => {
            log::debug!("no conditional symbology procedure {name:?}");
            vec![QUESTION_MARK.to_string()]
        }
    }
}

/// Whether procedure `name` moves `f` to the DISPLAYBASE category, so it
/// shows whatever display category the mariner picked. OpenCPN does this
/// for isolated dangers (UDWHAZ03, from OBSTRN04 and WRECKS02) and for the
/// safety contour (DEPCNT02), whose lookups are in lower categories.
pub fn promoted_to_base(name: &str, f: &Feature, s: &S52Settings, ctx: &CellContext) -> bool {
    match name {
        "DEPCNT02" => depcnt::is_safety_contour(f, s, ctx),
        "OBSTRN04" | "OBSTRN07" => obstrn::isolated_danger(f, obstrn::obstrn_depth(f), s, ctx),
        "WRECKS02" | "WRECKS05" => {
            !wrecks::safe_clearance(f) && obstrn::isolated_danger(f, wrecks::wreck_depth(f), s, ctx)
        }
        _ => false,
    }
}

/// The fill of a CM93 danger area by its own attributes: by its depth,
/// else by its water level. No depth is made up.
fn danger_fill(f: &Feature, s: &S52Settings) -> &'static str {
    match num(f, "VALSOU") {
        Some(v) if v < 0.0 => "DEPIT",
        Some(v) if v <= s.safety_m => "DEPVS",
        Some(v) => depare::seabed01(v, v + 0.01, s),
        None => match int(f, "WATLEV") {
            Some(1 | 2) => "CHBRN",
            Some(4) => "DEPIT",
            _ => "DEPVS",
        },
    }
}

/// `WATLEV` 4: covers and uncovers.
pub(crate) fn covers_and_uncovers(f: &Feature) -> bool {
    int(f, "WATLEV") == Some(4)
}

/// Whether `f` is a depth area of ground that dries: it covers and
/// uncovers (CM93's `ITDARE`), or its shallowest depth is below 0.
pub(crate) fn is_drying(f: &Feature) -> bool {
    matches!(f.class.as_str(), "DEPARE" | "DRGARE")
        && f.prim == Prim::Area
        && (covers_and_uncovers(f) || num(f, "DRVAL1").is_some_and(|d| d < 0.0))
}

/// The fill of CM93 danger area `f`: [`danger_fill`], but never water over
/// ground that dries. A danger lies on such ground when a drying depth
/// area holds its reference point, inside its own rings.
pub(crate) fn cm93_danger_fill(f: &Feature, s: &S52Settings, ctx: &CellContext) -> &'static str {
    let colour = danger_fill(f, s);
    if colour.starts_with("DEP") && colour != "DEPIT" && obstrn::on_drying_ground(f, ctx) {
        "DEPIT"
    } else {
        colour
    }
}

/// A number attribute: absent, blank, non-numeric or non-finite is `None`.
fn num(f: &Feature, attr: &str) -> Option<f64> {
    f.attrs
        .get(attr)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// A whole-number (enumerated) attribute; `None` as for [`num`], or when
/// it is not a whole number.
fn int(f: &Feature, attr: &str) -> Option<i64> {
    let v = num(f, attr)?;
    (v.fract() == 0.0 && v.abs() < 1e15).then_some(v as i64)
}

/// A list attribute (`1,3`) as numbers, skipping items that are not
/// whole numbers.
fn list(f: &Feature, attr: &str) -> Vec<i64> {
    let Some(v) = f.attrs.get(attr) else {
        return Vec::new();
    };
    v.split(',')
        .filter_map(|i| i.trim().parse::<f64>().ok())
        .filter(|i| i.is_finite() && i.fract() == 0.0 && i.abs() < 1e15)
        .map(|i| i as i64)
        .collect()
}

/// Whether `f` has a non-blank value for `attr`.
fn has(f: &Feature, attr: &str) -> bool {
    f.attrs.get(attr).is_some_and(|v| !v.trim().is_empty())
}

/// Appends the items of an instruction string (`;`-separated, as the
/// OpenCPN procedures build them) to `out`.
fn push(out: &mut Vec<String>, items: &str) {
    out.extend(
        items
            .split(';')
            .map(str::trim)
            .filter(|i| !i.is_empty())
            .map(str::to_string),
    );
}
