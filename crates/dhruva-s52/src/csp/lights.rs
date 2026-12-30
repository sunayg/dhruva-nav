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

//! LIGHTS06 (also called as LIGHTS05) and its light description, LITDSN01.

use super::{int, list, num};
use dhruva_s57::Feature;

/// A light: a flare or an all-round circle when it has no sectors, sector
/// arcs when it has, and its description as text.
///
/// The sector's outline arc carries the sector leg length (25 mm, OpenCPN's
/// `sector_radius`); the builder draws the legs from it. A sector limit
/// outside 0..=360 degrees is bad data: no arc is drawn for it (the
/// description still is). OpenCPN shows the description only once per position
/// (a static "last light" check); here every light gets its own, and
/// label placement removes overlaps.
pub(super) fn lights06(f: &Feature) -> Vec<String> {
    let mut out = Vec::new();
    let valnmr_nm = num(f, "VALNMR").unwrap_or(9.0);
    let catlit = list(f, "CATLIT");
    if catlit.iter().any(|c| matches!(c, 8 | 11)) {
        out.push("SY(LIGHTS82)".to_string());
    } else if catlit.contains(&9) {
        out.push("SY(LIGHTS81)".to_string());
    } else {
        let mut colours = list(f, "COLOUR");
        if colours.is_empty() {
            colours.push(12); // magenta
        }
        match (num(f, "SECTR1"), num(f, "SECTR2")) {
            (Some(sectr1_deg), Some(sectr2_deg))
                if !valid_sector(sectr1_deg) || !valid_sector(sectr2_deg) =>
            {
                log::debug!("light sector {sectr1_deg}..{sectr2_deg} is not a bearing; no arc");
            }
            (Some(sectr1_deg), Some(sectr2_deg)) => {
                let sweep = if sectr1_deg > sectr2_deg {
                    sectr2_deg - sectr1_deg + 360.0
                } else {
                    sectr2_deg - sectr1_deg
                };
                if sweep < 1.0 || sweep == 360.0 {
                    all_round(&mut out, &colours, valnmr_nm);
                } else {
                    sector(&mut out, f, &colours, valnmr_nm, sectr1_deg, sectr2_deg);
                }
            }
            _ => {
                // "\001\016" in OpenCPN: CATLIT 1 (directional) or 14.
                // OpenCPN never fills in the orientation, so such a light
                // without sectors is always a question mark.
                if catlit.iter().any(|c| matches!(c, 1 | 14)) {
                    out.push("SY(QUESMRK1)".to_string());
                } else if valnmr_nm < 10.0 {
                    out.push(format!("SY({},135)", flare_symbol(&colours)));
                } else {
                    all_round(&mut out, &colours, valnmr_nm);
                }
            }
        }
    }
    let text = litdsn01(f);
    if !text.is_empty() {
        out.push(format!("TX('{text}',3,2,3,'15110',2,0,CHBLK,23)"));
    }
    out
}

/// Sector leg length in millimetres (OpenCPN's `sector_radius`). S-52
/// lets the mariner extend the legs to the light's range; Dhruva has no
/// such setting yet, so they are always this long.
const SECTOR_LEG_MM: f64 = 25.0;

/// SECTR1 and SECTR2 are bearings, 0..=360 degrees.
fn valid_sector(deg: f64) -> bool {
    (0.0..=360.0).contains(&deg)
}

fn has_any(colours: &[i64], wanted: &[i64]) -> bool {
    colours.iter().any(|c| wanted.contains(c))
}

/// `_selSYcol` for a flare: the symbol by colour.
fn flare_symbol(colours: &[i64]) -> &'static str {
    match colours.len() {
        1 if has_any(colours, &[3]) => "LIGHTS11",
        1 if has_any(colours, &[4]) => "LIGHTS12",
        1 if has_any(colours, &[1, 6, 9]) => "LIGHTS13",
        2 if has_any(colours, &[1]) && has_any(colours, &[3]) => "LIGHTS11",
        2 if has_any(colours, &[1]) && has_any(colours, &[4]) => "LIGHTS12",
        _ => "LITDEF11",
    }
}

/// `_selSYcol` for an all-round light: a full circle whose colour and
/// radius follow the light's colour and range (an OpenCPN extension).
fn all_round(out: &mut Vec<String>, colours: &[i64], valnmr_nm: f64) {
    let radius_mm = if valnmr_nm > 0.0 {
        if valnmr_nm < 7.0 {
            3
        } else if valnmr_nm < 15.0 {
            10
        } else if valnmr_nm < 30.0 {
            15
        } else {
            20
        }
    } else {
        3
    };
    let (colour, extra) = match colours.len() {
        1 if has_any(colours, &[3]) => ("LITRD", 1),
        1 if has_any(colours, &[4]) => ("LITGN", 0),
        1 if has_any(colours, &[1, 6, 9]) => ("LITYW", 2),
        1 if has_any(colours, &[12]) => ("CHMGD", 3),
        2 if has_any(colours, &[1]) && has_any(colours, &[3]) => ("LITRD", 1),
        2 if has_any(colours, &[1]) && has_any(colours, &[4]) => ("LITGN", 0),
        _ => ("CHMGD", 5),
    };
    let r_mm = radius_mm + extra;
    out.push(format!("AR(OUTLW,4,0,360,{r_mm})"));
    out.push(format!("AR({colour},2,0,360,{r_mm})"));
}

/// A sector light: an outline arc and a coloured arc over the sector.
fn sector(
    out: &mut Vec<String>,
    f: &Feature,
    colours: &[i64],
    valnmr_nm: f64,
    sectr1_deg: f64,
    sectr2_deg: f64,
) {
    let radius_mm = if valnmr_nm > 0.0 {
        if valnmr_nm < 15.0 {
            10.0
        } else if valnmr_nm < 30.0 {
            15.0
        } else {
            20.0
        }
    } else {
        20.0
    };
    let (mut outline, mut colour) = match colours.len() {
        1 if has_any(colours, &[3]) => (("OUTLW", 4), ("LITRD", 2)),
        1 if has_any(colours, &[4]) => (("OUTLW", 4), ("LITGN", 2)),
        1 if has_any(colours, &[1, 6, 11]) => (("OUTLW", 4), ("LITYW", 2)),
        2 if has_any(colours, &[1]) && has_any(colours, &[3]) => (("OUTLW", 4), ("LITRD", 2)),
        2 if has_any(colours, &[1]) && has_any(colours, &[4]) => (("OUTLW", 4), ("LITGN", 2)),
        _ => (("OUTLW", 4), ("CHMGD", 2)),
    };
    // Obscured, faint or unintensified sector.
    if has_any(&list(f, "LITVIS"), &[3, 7, 8]) {
        outline = ("CHBLK", 4);
        colour = ("CHBRN", 1);
    }
    let to = if sectr2_deg <= sectr1_deg {
        sectr2_deg + 360.0
    } else {
        sectr2_deg
    };
    // The legs go with the outline only, so they are drawn once.
    for ((c, w), leg_mm) in [(outline, SECTOR_LEG_MM), (colour, 0.0)] {
        out.push(format!(
            "AR({c},{w},{sectr1_deg},{to},{radius_mm},{leg_mm})"
        ));
    }
}

/// The light of `f` as a paper chart writes it (`Fl R 4s 4M`): LITDSN01
/// with `M` for miles. A sector light keeps its colour and range, which the
/// chart shows by its arcs, and says which bearings it is seen on. `None`
/// when nothing is known.
pub fn light_description(f: &Feature) -> Option<String> {
    // No chart text is drawn here, so nothing needs the TX-safe wording.
    let mut text = describe_light(f, true);
    if text.is_empty() {
        return None;
    }
    if let (Some(from_deg), Some(to_deg)) = (num(f, "SECTR1"), num(f, "SECTR2"))
        && valid_sector(from_deg)
        && valid_sector(to_deg)
        && from_deg != to_deg
    {
        text.push_str(&format!(", seen on {from_deg:03.0}°–{to_deg:03.0}°"));
    }
    Some(text)
}

/// LITDSN01: the light description as on a paper chart, e.g.
/// `Fl(2) W 10s 12m 8Nm`. Empty when nothing is known.
fn litdsn01(f: &Feature) -> String {
    describe_light(f, false)
}

/// [`litdsn01`]; `paper` gives [`light_description`]'s wording: `M` for
/// miles, and colour and range for a sector light too.
fn describe_light(f: &Feature, paper: bool) -> String {
    let mut text = String::new();
    let mut post = "";
    let mut two_groups = false;
    if let Some(litchr) = int(f, "LITCHR") {
        let (name, two) = match litchr {
            1 => ("F", false),
            2 => ("Fl", false),
            3 => ("LFl", false),
            4 => ("Q", false),
            5 => ("VQ", false),
            6 => ("UQ", false),
            7 => ("Iso", false),
            8 => ("Occ", false),
            9 => ("IQ", false),
            10 => ("IVQ", false),
            11 => ("IUQ", false),
            12 => ("Mo", false),
            13 => ("F + Fl", true),
            14 => ("Fl + LFl", true),
            15 => ("Occ + Fl", true),
            16 => ("F + LFl", true),
            17 => ("Al Occ", false),
            18 => ("Al LFl", false),
            19 => ("Al Fl", false),
            20 => ("Al Grp", false),
            21 | 23 => {
                post = " (vert)";
                ("F", false)
            }
            22 | 24 => {
                post = " (horz)";
                ("F", false)
            }
            25 => ("Q + LFl", true),
            26 => ("VQ + LFl", true),
            27 => ("UQ + LFl", true),
            28 => ("Alt", false),
            29 => ("F + Alt", true),
            _ => ("", false),
        };
        text.push_str(name);
        two_groups = two;
    }

    // Two characters ("F + Fl"): a group mark after the first, filled in
    // from SIGGRP below.
    let mut first_group_at = None;
    if two_groups && let Some(space) = text.find(' ') {
        text.insert_str(space, "(?)");
        first_group_at = Some(space + 1);
    }

    // SIGGRP, e.g. "(2)" or "(2)(1)". Quotes and separators would break
    // the TX instruction, so they are dropped.
    let siggrp: String = f
        .attrs
        .get("SIGGRP")
        .map(|v| {
            v.trim()
                .chars()
                .filter(|c| !matches!(c, '\'' | ';'))
                .collect()
        })
        .unwrap_or_default();
    if !siggrp.is_empty() {
        if two_groups {
            let groups = siggrp.split(['(', ')']).filter(|g| !g.is_empty()).take(2);
            for (n, g) in groups.enumerate() {
                match (n, first_group_at) {
                    (0, Some(at)) => {
                        // OpenCPN replaces the "?" with the group's first
                        // character.
                        let c = g.chars().next().unwrap_or('?');
                        text.replace_range(at..at + 1, &c.to_string());
                    }
                    _ if g != "1" => text.push_str(&format!("({g})")),
                    _ => {}
                }
            }
        } else if siggrp != "(1)" {
            text.push_str(&siggrp);
        }
    }

    // Colours, except for sector lights (each sector is its own light).
    let sectored = !paper && num(f, "SECTR1").is_some();
    if !sectored {
        let colours = list(f, "COLOUR");
        if !colours.is_empty() {
            text.push(' ');
        }
        for c in colours {
            match c {
                1 => text.push('W'),
                3 => text.push('R'),
                4 => text.push('G'),
                6 => text.push('Y'),
                _ => {}
            }
        }
    }

    if let Some(sigper) = num(f, "SIGPER") {
        if (sigper.round() - sigper).abs() > 0.01 {
            text.push_str(&format!(" {sigper:.1}s"));
        } else {
            text.push_str(&format!(" {sigper:.0}s"));
        }
    }
    if let Some(height) = num(f, "HEIGHT") {
        text.push_str(&format!(" {height:.0}m"));
    }
    if let Some(valnmr_nm) = num(f, "VALNMR")
        && !sectored
    {
        let miles = if paper { "M" } else { "Nm" };
        text.push_str(&format!(" {valnmr_nm:.0}{miles}"));
    }
    text.push_str(post);
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_core::{Bounds, LatLon};
    use dhruva_s57::{Geometry, Prim};

    fn light(attrs: &[(&str, &str)]) -> Feature {
        let p = LatLon { lat: 1.0, lon: 2.0 };
        Feature {
            class: "LIGHTS".into(),
            prim: Prim::Point,
            attrs: attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            geometry: Geometry::Point(p),
            bounds: Bounds {
                south: p.lat,
                west: p.lon,
                north: p.lat,
                east: p.lon,
            },
            scamin: None,
            strokes: None,
            area: None,
        }
    }

    #[test]
    fn a_light_reads_as_on_a_paper_chart() {
        let f = light(&[
            ("LITCHR", "2"),
            ("COLOUR", "3"),
            ("SIGPER", "4"),
            ("VALNMR", "4"),
        ]);
        assert_eq!(light_description(&f).as_deref(), Some("Fl R 4s 4M"));
    }

    #[test]
    fn a_sector_light_keeps_colour_range_and_bearings() {
        let f = light(&[
            ("LITCHR", "2"),
            ("COLOUR", "3"),
            ("SIGPER", "4"),
            ("VALNMR", "4"),
            ("SECTR1", "45"),
            ("SECTR2", "90"),
        ]);
        assert_eq!(
            light_description(&f).as_deref(),
            Some("Fl R 4s 4M, seen on 045°–090°")
        );
    }

    #[test]
    fn a_bad_sector_says_no_bearings() {
        let f = light(&[
            ("LITCHR", "2"),
            ("COLOUR", "4"),
            ("SECTR1", "900"),
            ("SECTR2", "junk"),
        ]);
        assert_eq!(light_description(&f).as_deref(), Some("Fl G"));
    }

    #[test]
    fn nothing_known_says_nothing() {
        assert_eq!(light_description(&light(&[])), None);
        assert_eq!(
            light_description(&light(&[("SIGPER", "x"), ("COLOUR", "")])),
            None
        );
    }
}
