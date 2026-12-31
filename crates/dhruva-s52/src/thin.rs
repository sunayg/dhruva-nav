// SPDX-License-Identifier: GPL-3.0-or-later

//! Thinning of a zoomed-out CM93 chart: which objects are drawn at which
//! view scale. See `docs/superpowers/plans/2026-12-30-cleaner-zoomed-out-chart.md`.

use crate::build::Shown;
use crate::portray::is_danger;
use crate::{DisplayCategory, Instruction, Rotation, S52Settings};
use dhruva_s57::{CellSource, Feature, Prim};

/// Scale denominators (view scale) up to which each group is drawn.
const FAR: f64 = 650_000.0;
const MID: f64 = 160_000.0;
const NEAR: f64 = 80_000.0;
/// Deeper than this (metres) a danger is thinned like a buoy.
const DEEP_DANGER_M: f64 = 30.0;
/// A light of less range than this (nautical miles) is thinned.
const MAJOR_LIGHT_NM: f64 = 10.0;
/// The flare drawn in place of a light's sector rings.
const FLARE: &str = "LIGHTS13";
const FLARE_DEG: f32 = 135.0;

/// A finite number in an attribute value, if it holds one.
fn number(f: &Feature, attr: &str) -> Option<f64> {
    f.attrs
        .get(attr)
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

/// Whether `f` is a light known to reach 10 nm or more.
pub fn is_major_light(f: &Feature) -> bool {
    f.class == "LIGHTS" && number(f, "VALNMR").is_some_and(|r| r >= MAJOR_LIGHT_NM)
}

/// Whether an object is part of a lighthouse: a major light, or the
/// structure at its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lighthouse {
    No,
    /// The light has no structure drawn at its place.
    Bare,
    Towered,
}

/// Whether an object of this class, at the place of a major light, is the
/// light itself or the structure it stands on.
pub(crate) fn is_lighthouse_part(class: &str) -> bool {
    matches!(
        class,
        "LIGHTS" | "TOWERS" | "LNDMRK" | "BUISGL" | "SILTNK" | "MORFAC" | "PILPNT"
    )
}

/// The scale denominator above which `f` is not drawn; `None` is always
/// drawn.
pub(crate) fn show_from(f: &Feature) -> Option<f64> {
    let class = f.class.as_str();
    let conspicuous = number(f, "CONVIS") == Some(1.0) || number(f, "CONRAD") == Some(1.0);
    match class {
        "LIGHTS" => number(f, "VALNMR")
            .is_some_and(|r| r < MAJOR_LIGHT_NM)
            .then_some(FAR),
        "WRECKS" | "OBSTRN" | "UWTROC" => number(f, "VALSOU")
            .is_some_and(|d| d > DEEP_DANGER_M)
            .then_some(FAR),
        // Coast, land, depths, platforms, isolated dangers, light vessels
        // and floats, traffic lanes, fairways, leading lines, bridges, names.
        "_texto" | "ZEMCNT" | "$AREAS" | "LAKSHR" | "DOCARE" | "CAUSWY" | "BRIDGE" | "DAMCON"
        | "FAIRWY" | "RCRTCL" | "RECTRC" | "NAVLNE" | "OFSPLF" | "LITVES" | "LITFLT" | "BOYISD"
        | "BCNISD" | "TSSLPT" | "TSSBND" | "TSELNE" | "TSEZNE" | "TSSRON" | "TSSCRS" | "ISTZNE"
        | "PRCARE" | "DWRTPT" | "DWRTCL" | "TWRTPT" | "LNDARE" | "DEPARE" | "DRGARE" | "UNSARE"
        | "COALNE" | "SLCONS" | "DEPCNT" | "SEAARE" | "LNDRGN" | "PONTON" | "FLODOC" | "HULKES"
        | "LAKARE" | "RIVERS" | "CANALS" | "NEWOBJ" | "LOGPON" | "WATTUR" | "OILBAR" | "ICEARE" => {
            None
        }
        "BUAARE" if f.prim == Prim::Area => None,
        _ if class.starts_with("M_") || class.bytes().all(|b| b.is_ascii_digit()) => None,
        "CTNARE" if f.prim == Prim::Point => Some(NEAR),
        "BCNSPP" => Some(MID),
        _ if class.starts_with("BOY") || class.starts_with("BCN") => Some(FAR),
        "RESARE" | "RECTRK" => Some(FAR),
        "TOWERS" | "LNDMRK" | "SILTNK" | "BUISGL" | "MORFAC" | "PILPNT" => {
            Some(if conspicuous { MID } else { NEAR })
        }
        "TOPMAR" | "DAYMAR" | "FOGSIG" | "RTPBCN" | "RADRFL" | "RADSTA" | "CTNARE" | "ACHARE"
        | "PILBOP" | "CBLSUB" | "CBLARE" | "PIPSOL" | "PIPARE" | "DMPGRD" | "MIPARE" | "CBLOHD"
        | "MARCUL" | "FSHFAC" | "OSPARE" => Some(MID),
        // Notices, other buildings, signal stations, town names, the rest.
        _ => Some(NEAR),
    }
}

/// Takes from `instructions` what is not drawn at `scale`: sector rings
/// (a plain flare stands in for them), the names of built-up areas, and
/// symbols in the middle of areas. A wreck, rock or obstruction keeps its
/// symbol, and so does an area that is always shown (a traffic lane is
/// drawn by its centre arrow alone), but not a built-up area.
fn thin_instructions(
    f: &Feature,
    scale: f64,
    lighthouse: Lighthouse,
    instructions: &mut Vec<(Instruction, u8)>,
) {
    if scale > MID
        && lighthouse != Lighthouse::Towered
        && instructions
            .iter()
            .any(|(i, _)| matches!(i, Instruction::Arc { .. }))
    {
        let priority = instructions.first().map_or(0, |&(_, p)| p);
        // A major light keeps its rings, with the flare to mark the middle.
        if lighthouse == Lighthouse::No {
            instructions.retain(|(i, _)| matches!(i, Instruction::Text { .. }));
        }
        instructions.push((
            Instruction::Symbol {
                name: FLARE.to_string(),
                rotation: Rotation::Degrees(FLARE_DEG),
            },
            priority,
        ));
    }
    if scale > NEAR && f.class == "BUAARE" {
        instructions.retain(|(i, _)| !matches!(i, Instruction::Text { .. }));
    }
    let keeps_symbols = is_danger(&f.class) || (show_from(f).is_none() && f.class != "BUAARE");
    if scale > NEAR && f.prim == Prim::Area && !keeps_symbols {
        instructions.retain(|(i, _)| !matches!(i, Instruction::Symbol { .. }));
    }
}

/// At a view scale above this (1:160 000) symbols are drawn smaller.
const SMALL_SYMBOLS_ABOVE: f64 = MID;
/// The factors, by what the symbol is.
const DANGER_SIZE: f32 = 0.5;
const TOPMARK_SIZE: f32 = 0.8;
const OTHER_SIZE: f32 = 0.65;
const LIGHTHOUSE_TOWER_SIZE: f32 = 0.8;
/// A symbol is not drawn under this many millimetres on its longest side
/// unless it is already smaller at full size.
const MIN_SYMBOL_MM: f64 = 3.0;

/// The size factor (0 excluded, at most 1) of the symbols of one feature of
/// `class` whose largest symbol is `largest_mm` on its longest side at full
/// size, at view scale `scale`. Depth figures keep their full size.
pub(crate) fn symbol_size(
    class: &str,
    largest_mm: f64,
    has_depth: bool,
    major: bool,
    scale: f64,
) -> f32 {
    let small = scale > SMALL_SYMBOLS_ABOVE;
    if !small || has_depth || !(largest_mm > 0.0 && largest_mm.is_finite()) {
        return 1.0;
    }
    let want = match class {
        "LIGHTS" if major => 1.0,
        _ if major => LIGHTHOUSE_TOWER_SIZE,
        "WRECKS" | "OBSTRN" | "UWTROC" => DANGER_SIZE,
        "TOPMAR" | "DAYMAR" => TOPMARK_SIZE,
        _ => OTHER_SIZE,
    };
    let floor = (MIN_SYMBOL_MM / largest_mm) as f32;
    want.max(floor).min(1.0)
}

/// `shown`, thinned for view scale `scale`, or `None` when the object is
/// left out of the drawing. Only CM93 is thinned (an ENC gives its own
/// limits), and not at the detail "All". A danger area is never left out:
/// beyond its limit it keeps its fill, or a gap would be left (issue 359).
pub(crate) fn thin<'l>(
    shown: Shown<'l>,
    f: &Feature,
    source: CellSource,
    s: &S52Settings,
    scale: f64,
    lighthouse: Lighthouse,
) -> Option<Shown<'l>> {
    if source != CellSource::Cm93 || s.category == DisplayCategory::Other {
        return Some(shown);
    }
    let Shown::Drawn {
        lookup,
        mut instructions,
    } = shown
    else {
        return Some(shown);
    };
    if lighthouse == Lighthouse::No && show_from(f).is_some_and(|limit| scale > limit) {
        if !(is_danger(&f.class) && f.prim == Prim::Area) {
            return None;
        }
        instructions.retain(|(i, _)| matches!(i, Instruction::AreaFill { .. }));
    } else {
        thin_instructions(f, scale, lighthouse, &mut instructions);
    }
    (!instructions.is_empty()).then_some(Shown::Drawn {
        lookup,
        instructions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_core::{Bounds, LatLon};
    use dhruva_s57::Geometry;
    use std::collections::BTreeMap;

    fn feature(class: &str, prim: Prim, attrs: &[(&str, &str)]) -> Feature {
        let at = LatLon { lat: 0.0, lon: 0.0 };
        Feature {
            class: class.to_string(),
            prim,
            attrs: attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<BTreeMap<_, _>>(),
            bounds: Bounds {
                south: 0.0,
                west: 0.0,
                north: 0.0,
                east: 0.0,
            },
            geometry: Geometry::Point(at),
            scamin: None,
            strokes: None,
            area: None,
        }
    }

    fn limit(class: &str, prim: Prim, attrs: &[(&str, &str)]) -> Option<f64> {
        show_from(&feature(class, prim, attrs))
    }

    #[test]
    fn dangers_are_hidden_only_when_known_deeper_than_30_m() {
        for class in ["WRECKS", "OBSTRN", "UWTROC"] {
            let p = Prim::Point;
            assert_eq!(limit(class, p, &[("VALSOU", "30.5")]), Some(FAR));
            assert_eq!(limit(class, p, &[("VALSOU", " 45 ")]), Some(FAR));
            for v in ["30", "12", "-1", "", "abc", "NaN", "inf", "-inf", "1e999"] {
                assert_eq!(limit(class, p, &[("VALSOU", v)]), None, "{class} {v:?}");
            }
            assert_eq!(limit(class, p, &[]), None);
        }
    }

    #[test]
    fn a_light_with_no_usable_range_is_always_shown() {
        let p = Prim::Point;
        assert_eq!(limit("LIGHTS", p, &[("VALNMR", "9.9")]), Some(FAR));
        for v in ["10", "25", "", "far", "NaN"] {
            assert_eq!(limit("LIGHTS", p, &[("VALNMR", v)]), None, "{v:?}");
        }
        assert_eq!(limit("LIGHTS", p, &[]), None);
    }

    #[test]
    fn landmarks_depend_on_being_conspicuous() {
        let p = Prim::Point;
        assert_eq!(limit("LNDMRK", p, &[("CONVIS", "1")]), Some(MID));
        assert_eq!(limit("TOWERS", p, &[("CONRAD", "1")]), Some(MID));
        assert_eq!(limit("LNDMRK", p, &[("CONVIS", "2")]), Some(NEAR));
        assert_eq!(limit("BUISGL", p, &[]), Some(NEAR));
    }

    #[test]
    fn the_table() {
        let (pt, ar, ln) = (Prim::Point, Prim::Area, Prim::Line);
        for c in [
            "LNDARE", "DEPARE", "COALNE", "DEPCNT", "OFSPLF", "BOYISD", "BCNISD", "LITVES",
            "LITFLT", "TSSLPT", "TSSBND", "DWRTCL", "FAIRWY", "NAVLNE", "RECTRC", "BRIDGE",
            "_texto", "$AREAS", "ZEMCNT", "DOCARE", "M_COVR", "NEWOBJ", "LOGPON", "WATTUR",
            "OILBAR", "ICEARE", "7031",
        ] {
            assert_eq!(limit(c, pt, &[]), None, "{c}");
        }
        for c in ["BOYLAT", "BOYSPP", "BCNCAR", "BCNLAT", "RESARE", "RECTRK"] {
            assert_eq!(limit(c, pt, &[]), Some(FAR), "{c}");
        }
        for c in [
            "BCNSPP", "TOPMAR", "DAYMAR", "FOGSIG", "RTPBCN", "RADRFL", "RADSTA", "ACHARE",
            "PILBOP", "CBLSUB", "CBLARE", "CBLOHD", "PIPSOL", "PIPARE", "DMPGRD", "MIPARE",
            "MARCUL", "FSHFAC", "OSPARE",
        ] {
            assert_eq!(limit(c, pt, &[]), Some(MID), "{c}");
        }
        assert_eq!(limit("CTNARE", ar, &[]), Some(MID));
        assert_eq!(limit("CTNARE", ln, &[]), Some(MID));
        assert_eq!(limit("CTNARE", pt, &[]), Some(NEAR));
        assert_eq!(limit("BUAARE", ar, &[]), None);
        assert_eq!(limit("BUAARE", pt, &[]), Some(NEAR));
        for c in ["SISTAT", "SISTAW", "MORFAC", "$LINES", "HRBFAC", "LNDELV"] {
            assert_eq!(limit(c, pt, &[]), Some(NEAR), "{c}");
        }
    }

    fn symbol(name: &str) -> (Instruction, u8) {
        (
            Instruction::Symbol {
                name: name.into(),
                rotation: crate::Rotation::None,
            },
            5,
        )
    }

    fn text() -> (Instruction, u8) {
        (
            Instruction::Text {
                text: "Name".into(),
                hjust: 1,
                vjust: 2,
                space: 2,
                body_pt: 10.0,
                colour: "CHBLK".into(),
                offset_body: [0.0, 0.0],
                group: 26,
            },
            5,
        )
    }

    #[test]
    fn a_built_up_area_loses_its_name_and_symbol_above_80000() {
        let f = feature("BUAARE", Prim::Area, &[]);
        let mut v = vec![symbol("BUAARE02"), text()];
        thin_instructions(&f, NEAR * 1.01, Lighthouse::No, &mut v);
        assert!(v.is_empty(), "{}", v.len());
        let mut v = vec![symbol("BUAARE02"), text()];
        thin_instructions(&f, NEAR * 0.99, Lighthouse::No, &mut v);
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn a_danger_area_keeps_its_symbol() {
        for class in ["WRECKS", "OBSTRN", "UWTROC"] {
            let f = feature(class, Prim::Area, &[]);
            let mut v = vec![symbol("ISODGR01")];
            thin_instructions(&f, 5_000_000.0, Lighthouse::No, &mut v);
            assert_eq!(v.len(), 1, "{class}");
        }
    }

    #[test]
    fn an_always_shown_area_keeps_its_symbol() {
        for class in ["TSSLPT", "ISTZNE", "PRCARE", "DWRTPT"] {
            let f = feature(class, Prim::Area, &[]);
            let mut v = vec![symbol("TSSLPT51")];
            thin_instructions(&f, 5_000_000.0, Lighthouse::No, &mut v);
            assert_eq!(v.len(), 1, "{class}");
        }
        let f = feature("RESARE", Prim::Area, &[]);
        let mut v = vec![symbol("RESARE51")];
        thin_instructions(&f, NEAR * 1.01, Lighthouse::No, &mut v);
        assert!(v.is_empty());
    }

    #[test]
    fn a_point_keeps_its_symbol() {
        let f = feature("BOYLAT", Prim::Point, &[]);
        let mut v = vec![symbol("BOYLAT14")];
        thin_instructions(&f, 5_000_000.0, Lighthouse::No, &mut v);
        assert_eq!(v.len(), 1);
    }

    #[test]
    fn symbols_are_full_size_up_to_160000() {
        for scale in [1.0, 20_000.0, 160_000.0] {
            for class in ["BOYLAT", "WRECKS", "TOPMAR", "LIGHTS"] {
                assert_eq!(symbol_size(class, 8.0, false, false, scale), 1.0, "{class}");
            }
        }
    }

    #[test]
    fn symbols_shrink_by_class_above_160000() {
        let just_over = 160_001.0;
        for (class, want) in [
            ("WRECKS", 0.5),
            ("OBSTRN", 0.5),
            ("UWTROC", 0.5),
            ("TOPMAR", 0.8),
            ("DAYMAR", 0.8),
            ("BOYLAT", 0.65),
            ("LIGHTS", 0.65),
            ("LNDMRK", 0.65),
        ] {
            for scale in [just_over, 400_000.0, 5_000_000.0] {
                assert_eq!(
                    symbol_size(class, 10.0, false, false, scale),
                    want,
                    "{class}"
                );
            }
        }
    }

    #[test]
    fn a_symbol_is_never_drawn_under_3_mm() {
        let scale = 400_000.0;
        // 5 mm at 0.5 would be 2.5 mm: the floor lifts it to 3 / 5.
        let got = symbol_size("WRECKS", 5.0, false, false, scale);
        assert!((got - 0.6).abs() < 1e-6, "{got}");
        let got = symbol_size("BOYLAT", 4.0, false, false, scale);
        assert!((got - 0.75).abs() < 1e-6, "{got}");
        // 6 mm at 0.5 is exactly 3 mm.
        assert_eq!(symbol_size("WRECKS", 6.0, false, false, scale), 0.5);
        // Already under 3 mm: full size, never bigger.
        assert_eq!(symbol_size("WRECKS", 3.0, false, false, scale), 1.0);
        assert_eq!(symbol_size("BOYLAT", 2.0, false, false, scale), 1.0);
        for mm in [3.0, 3.1, 4.0, 7.0, 20.0, 100.0] {
            let k = f64::from(symbol_size("WRECKS", mm, false, false, scale));
            assert!(k * mm >= 3.0 - 1e-6 && k <= 1.0, "{mm}: {k}");
        }
    }

    #[test]
    fn depth_figures_and_bad_sizes_stay_full_size() {
        assert_eq!(symbol_size("WRECKS", 10.0, true, false, 400_000.0), 1.0);
        assert_eq!(symbol_size("BOYLAT", 10.0, true, false, 400_000.0), 1.0);
        for mm in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                symbol_size("BOYLAT", mm, false, false, 400_000.0),
                1.0,
                "{mm}"
            );
        }
        assert_eq!(symbol_size("BOYLAT", 10.0, false, false, f64::NAN), 1.0);
    }
}
