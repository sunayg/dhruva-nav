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

//! OBSTRN04 (obstructions and underwater rocks), with the sub-procedures
//! UDWHAZ03 (isolated dangers) and QUAPNT01 (low positional accuracy)
//! that WRECKS02 shares.

use super::{has, int, num, push, sounding};
use crate::build::feature_index;
use crate::portray::is_danger;
use crate::{CellContext, S52Settings};
use dhruva_core::{Bounds, LatLon, norm_lon, rings_contain};
use dhruva_s57::{CellSource, Feature, Geometry, PreparedCell, Prim};

/// Obstructions shallower than the safety contour that lie in water deeper
/// than it get the isolated danger symbol; others are drawn by their depth
/// and water level.
pub(super) fn obstrn04(f: &Feature, s: &S52Settings, ctx: &CellContext) -> Vec<String> {
    let valsou_m = num(f, "VALSOU");
    let sndfrm02 = valsou_m.map(|v| sounding(f, v, s)).unwrap_or_default();
    let udwhaz = udwhaz03(f, obstrn_depth(f), s, ctx);
    let quapnt = quapnt01(f);
    let mut out = Vec::new();
    let uwtroc = f.class == "UWTROC";
    let watlev = int(f, "WATLEV");

    match f.prim {
        Prim::Point => {
            if !udwhaz.is_empty() {
                out.extend(udwhaz);
                out.extend(quapnt);
            } else {
                let mut with_sounding = false;
                let symbol = match valsou_m {
                    Some(v) if v <= 20.0 => {
                        with_sounding = true;
                        if uwtroc {
                            match watlev {
                                Some(4 | 5) => {
                                    with_sounding = false;
                                    "UWTROC04"
                                }
                                _ => "DANGER51",
                            }
                        } else {
                            match watlev {
                                None => "DANGER01",
                                Some(1 | 2) => {
                                    with_sounding = false;
                                    "LNDARE01"
                                }
                                Some(3) => "DANGER52",
                                Some(4 | 5) => "DANGER53",
                                Some(_) => "DANGER51",
                            }
                        }
                    }
                    Some(_) => {
                        with_sounding = true;
                        "DANGER52"
                    }
                    None if uwtroc => match watlev {
                        Some(2) => "LNDARE01",
                        Some(3) => "UWTROC03",
                        _ => "UWTROC04",
                    },
                    None => match watlev {
                        Some(1 | 2) => "OBSTRN11",
                        Some(4 | 5) => "OBSTRN03",
                        _ => "OBSTRN01",
                    },
                };
                out.push(format!("SY({symbol})"));
                if with_sounding {
                    out.extend(sndfrm02);
                }
                out.extend(quapnt);
            }
        }
        Prim::Line => {
            if poor_quapos(f) {
                let style = if udwhaz.is_empty() {
                    "LC(LOWACC31)"
                } else {
                    "LC(LOWACC41)"
                };
                out.push(style.to_string());
            } else if !udwhaz.is_empty() {
                // The isolated danger symbol is not drawn on lines.
                out.push("LS(DOTT,2,CHBLK)".to_string());
            } else {
                match valsou_m {
                    Some(v) if v > 20.0 => out.push("LS(DASH,2,CHBLK)".to_string()),
                    _ => out.push("LS(DOTT,2,CHBLK)".to_string()),
                }
                if valsou_m.is_some_and(|v| v <= 20.0) {
                    out.extend(sndfrm02);
                }
            }
        }
        Prim::Area => {
            if !udwhaz.is_empty() {
                push(&mut out, "AC(DEPVS);AP(FOULAR01);LS(DOTT,2,CHBLK)");
                out.extend(udwhaz);
            } else if let Some(v) = valsou_m {
                let edge = if v <= 20.0 {
                    "LS(DOTT,2,CHBLK)"
                } else {
                    "LS(DASH,2,CHBLK)"
                };
                out.push(edge.to_string());
                out.extend(sndfrm02);
            } else {
                let items = match watlev {
                    Some(1 | 2) => "AC(CHBRN);LS(SOLD,2,CSTLN)",
                    Some(4) => "AC(DEPIT);LS(DASH,2,CSTLN)",
                    Some(3 | 5) if int(f, "CATOBS") == Some(6) => {
                        "AC(DEPVS);AP(FOULAR01);LS(DOTT,2,CHBLK)"
                    }
                    _ => "AC(DEPVS);LS(DOTT,2,CHBLK)",
                };
                push(&mut out, items);
            }
            out.extend(quapnt);
        }
    }
    // OpenCPN shows OBJNAM for obstructions ("Horn Rock").
    if has(f, "OBJNAM") {
        out.push("TX(OBJNAM,1,2,3,'15118',-1,-1,CHBLK,26)".to_string());
    }
    out
}

/// The depth OBSTRN04 uses for a danger: VALSOU, else a default.
pub(super) fn obstrn_depth(f: &Feature) -> Option<f64> {
    // OpenCPN's DEPVAL01 (the least depth of the depth areas under an
    // area) always answers "unknown", so the defaults apply.
    num(f, "VALSOU").or_else(|| default_depth(f))
}

/// The depth assumed for an obstruction with no VALSOU, from CATOBS,
/// WATLEV and EXPSOU; `None` (unknown) when EXPSOU is 1.
fn default_depth(f: &Feature) -> Option<f64> {
    if int(f, "EXPSOU") == Some(1) {
        return None;
    }
    if int(f, "CATOBS") == Some(6) {
        return Some(0.01);
    }
    Some(match int(f, "WATLEV") {
        Some(5) => 0.0,
        Some(3) => 0.01,
        _ => -15.0,
    })
}

/// UDWHAZ03: the isolated danger symbol for a danger of `depth` (`None`:
/// unknown) that is no deeper than the safety contour and lies in a depth
/// area at least as deep as the safety contour. Empty when it is not an
/// isolated danger.
///
/// The depth area is the first DEPARE or DRGARE area that contains the
/// danger's reference point ([`reference_point`]). With no cell, nothing
/// is around the danger, so only an unknown depth makes it isolated. In a
/// CM93 cell, see [`depth_round_m`].
pub(super) fn udwhaz03(
    f: &Feature,
    depth: Option<f64>,
    s: &S52Settings,
    ctx: &CellContext,
) -> Vec<String> {
    if isolated_danger(f, depth, s, ctx) && !matches!(int(f, "WATLEV"), Some(1 | 2)) {
        // OpenCPN draws ISODGR51; S-52 4.0's UDWHAZ05 draws ISODGR01.
        vec!["SY(ISODGR01)".to_string()]
    } else {
        Vec::new()
    }
}

/// UDWHAZ03's decision: whether the danger is isolated in safe water.
/// OpenCPN then moves the feature to the DISPLAYBASE category, also when
/// it dries and so gets no symbol (see [`super::promoted_to_base`]).
pub(super) fn isolated_danger(
    f: &Feature,
    depth: Option<f64>,
    s: &S52Settings,
    ctx: &CellContext,
) -> bool {
    let safety_m = s.safety_m;
    // As in OpenCPN, EXPSOU is only read when the depth is unknown.
    let expsou = if depth.is_none() {
        int(f, "EXPSOU")
    } else {
        None
    };
    if depth.is_none() && expsou != Some(1) {
        return true;
    }
    if expsou != Some(1) && !depth.is_some_and(|d| d <= safety_m) {
        return false;
    }
    // OpenCPN also tests a DRVAL2 for line depth areas, but only areas are
    // ever found around a danger.
    depth_round_m(f, ctx).is_some_and(|d| d >= safety_m) && expsou != Some(1)
}

/// The DRVAL1 of a depth area; 0 when it has none.
fn drval1_m(area: &Feature) -> f64 {
    num(area, "DRVAL1").unwrap_or(0.0)
}

/// The depth of the water a danger lies in, when some is charted: the
/// depth area at its reference point. CM93 cuts a danger area out of the
/// depth area round it, so there, when no depth area holds that point (or
/// the point is outside the danger, a concave one), it is the deepest
/// water touching the danger's edge. A point danger in such a gap takes
/// the water round the danger area that holds it.
fn depth_round_m(f: &Feature, ctx: &CellContext) -> Option<f64> {
    let at = reference_point(f)?;
    let here = ctx.depth_area_at(at).map(drval1_m);
    let Some(cell) = ctx.cell().filter(|c| c.cell.source == CellSource::Cm93) else {
        return here;
    };
    match &f.geometry {
        Geometry::Area(rings) if ctx.is_cm93_danger_area(f) => {
            if here.is_some() && rings_contain(rings, at) {
                here
            } else {
                water_round_m(f, cell, ctx)
            }
        }
        Geometry::Point(p) if here.is_none() => {
            let here = Bounds {
                south: p.lat,
                west: p.lon,
                north: p.lat,
                east: p.lon,
            };
            ctx.features_in(&here)
                .into_iter()
                .filter(|a| {
                    a.prim == Prim::Area
                        && is_danger(&a.class)
                        && matches!(&a.geometry, Geometry::Area(r) if rings_contain(r, *p))
                })
                .filter_map(|a| water_round_m(a, cell, ctx))
                .reduce(f64::max)
        }
        _ => here,
    }
}

/// Whether danger area `f` lies on ground that dries (see
/// [`super::cm93_danger_fill`]).
pub(super) fn on_drying_ground(f: &Feature, ctx: &CellContext) -> bool {
    let (Geometry::Area(rings), Some(at)) = (&f.geometry, reference_point(f)) else {
        return false;
    };
    let here = Bounds {
        south: at.lat,
        west: at.lon,
        north: at.lat,
        east: at.lon,
    };
    rings_contain(rings, at)
        && ctx.features_in(&here).into_iter().any(|a| {
            super::is_drying(a) && matches!(&a.geometry, Geometry::Area(r) if rings_contain(r, at))
        })
}

/// Most edges of a danger area looked out from.
const EDGES_LOOKED_FROM: usize = 16;
/// How far out from an edge the water is looked for.
const STEP_OUT_M: f64 = 5.0;
/// Metres in a degree of latitude.
const M_PER_DEG: f64 = 60.0 * dhruva_core::M_PER_NM;

/// The greatest DRVAL1 of the depth areas touching the edge of danger area
/// `f` of `cell`; `None` when there is none. Remembered in the cell.
fn water_round_m(f: &Feature, cell: &PreparedCell, ctx: &CellContext) -> Option<f64> {
    let find = || {
        let Geometry::Area(rings) = &f.geometry else {
            return None;
        };
        points_round(rings)
            .into_iter()
            .filter(|p| !rings_contain(rings, *p))
            .filter_map(|p| ctx.depth_area_at(p).map(drval1_m))
            .reduce(f64::max)
    };
    let index = feature_index(cell, f);
    // A copy of a feature (as the builder makes per QUAPOS) is not kept.
    match cell.cell.features.get(index) {
        Some(own) if std::ptr::eq(own, f) => cell.water_round_m(index, find),
        _ => find(),
    }
}

/// Points [`STEP_OUT_M`] to each side of the middle of up to
/// [`EDGES_LOOKED_FROM`] edges, spread evenly over `rings`.
fn points_round(rings: &[Vec<LatLon>]) -> Vec<LatLon> {
    // (middle, unit normal to the north and east).
    let edges: Vec<(LatLon, f64, f64)> = rings
        .iter()
        .flat_map(|r| r.windows(2))
        .filter_map(|w| {
            let (a, b) = (w[0], w[1]);
            let lat = (a.lat + b.lat) / 2.0;
            let dlon = norm_lon(b.lon - a.lon);
            let north = b.lat - a.lat;
            let east = dlon * lat.to_radians().cos();
            let len = north.hypot(east);
            let middle = LatLon {
                lat,
                lon: norm_lon(a.lon + dlon / 2.0),
            };
            (len > 0.0 && len.is_finite() && middle.lon.is_finite()).then_some((
                middle,
                east / len,
                -north / len,
            ))
        })
        .collect();
    let n = edges.len().min(EDGES_LOOKED_FROM);
    let mut out = Vec::with_capacity(2 * n);
    for k in 0..n {
        let (middle, north, east) = edges[k * edges.len() / n];
        let cos = middle.lat.to_radians().cos();
        for side in [-STEP_OUT_M, STEP_OUT_M] {
            let p = LatLon {
                lat: middle.lat + side * north / M_PER_DEG,
                lon: norm_lon(middle.lon + side * east / (M_PER_DEG * cos)),
            };
            if p.lat.is_finite() && p.lon.is_finite() {
                out.push(p);
            }
        }
    }
    out
}

/// QUAPNT01: a symbol for low positional accuracy (QUAPOS 2..=9).
pub(super) fn quapnt01(f: &Feature) -> Vec<String> {
    let Some(q) = int(f, "QUAPOS").filter(|q| (2..10).contains(q)) else {
        return Vec::new();
    };
    let symbol = match q {
        4 => "QUAPOS01",     // "PA"
        5 => "QUAPOS02",     // "PD"
        7 | 8 => "QUAPOS03", // "REP"
        _ => "LOWACC03",     // "?"
    };
    vec![format!("SY({symbol})")]
}

pub(super) fn poor_quapos(f: &Feature) -> bool {
    int(f, "QUAPOS").is_some_and(|q| (2..10).contains(&q))
}

/// The point OpenCPN tests against depth areas: a point feature's
/// position, or else the centre of the feature's bounds (in Mercator, as
/// OpenCPN's `S57Obj` base point).
pub(super) fn reference_point(f: &Feature) -> Option<LatLon> {
    match &f.geometry {
        Geometry::Point(p) => Some(*p),
        Geometry::Soundings(v) => v.first().map(|(p, _)| *p),
        Geometry::Line(_) | Geometry::Area(_) => {
            let b = f.bounds;
            let merc = |lat: f64| {
                (std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0)
                    .tan()
                    .ln()
            };
            let y = (merc(b.south) + merc(b.north)) / 2.0;
            let lat = (2.0 * y.exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
            let lon = if b.west <= b.east {
                (b.west + b.east) / 2.0
            } else {
                let mid = (b.west + b.east + 360.0) / 2.0;
                if mid > 180.0 { mid - 360.0 } else { mid }
            };
            (lat.is_finite() && lon.is_finite()).then_some(LatLon { lat, lon })
        }
    }
}
