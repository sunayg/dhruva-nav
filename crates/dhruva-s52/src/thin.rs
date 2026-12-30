// SPDX-License-Identifier: GPL-3.0-or-later

//! Thinning of a zoomed-out CM93 chart: which objects are drawn at which
//! view scale. See `docs/superpowers/plans/2026-12-30-cleaner-zoomed-out-chart.md`.

use crate::build::Shown;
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

fn is_danger(class: &str) -> bool {
    matches!(class, "WRECKS" | "OBSTRN" | "UWTROC")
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
fn thin_instructions(f: &Feature, scale: f64, instructions: &mut Vec<(Instruction, u8)>) {
    if scale > MID
        && instructions
            .iter()
            .any(|(i, _)| matches!(i, Instruction::Arc { .. }))
    {
        let priority = instructions.first().map_or(0, |&(_, p)| p);
        instructions.retain(|(i, _)| matches!(i, Instruction::Text { .. }));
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

/// `shown`, thinned for view scale `scale`, or `None` when the object is
/// left out of the drawing. Only CM93 is thinned (an ENC gives its own
/// limits), and not at the detail "All".
pub(crate) fn thin<'l>(
    shown: Shown<'l>,
    f: &Feature,
    source: CellSource,
    s: &S52Settings,
    scale: f64,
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
    if show_from(f).is_some_and(|limit| scale > limit) {
        return None;
    }
    thin_instructions(f, scale, &mut instructions);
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
        thin_instructions(&f, NEAR * 1.01, &mut v);
        assert!(v.is_empty(), "{}", v.len());
        let mut v = vec![symbol("BUAARE02"), text()];
        thin_instructions(&f, NEAR * 0.99, &mut v);
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn a_danger_area_keeps_its_symbol() {
        for class in ["WRECKS", "OBSTRN", "UWTROC"] {
            let f = feature(class, Prim::Area, &[]);
            let mut v = vec![symbol("ISODGR01")];
            thin_instructions(&f, 5_000_000.0, &mut v);
            assert_eq!(v.len(), 1, "{class}");
        }
    }

    #[test]
    fn an_always_shown_area_keeps_its_symbol() {
        for class in ["TSSLPT", "ISTZNE", "PRCARE", "DWRTPT"] {
            let f = feature(class, Prim::Area, &[]);
            let mut v = vec![symbol("TSSLPT51")];
            thin_instructions(&f, 5_000_000.0, &mut v);
            assert_eq!(v.len(), 1, "{class}");
        }
        let f = feature("RESARE", Prim::Area, &[]);
        let mut v = vec![symbol("RESARE51")];
        thin_instructions(&f, NEAR * 1.01, &mut v);
        assert!(v.is_empty());
    }

    #[test]
    fn a_point_keeps_its_symbol() {
        let f = feature("BOYLAT", Prim::Point, &[]);
        let mut v = vec![symbol("BOYLAT14")];
        thin_instructions(&f, 5_000_000.0, &mut v);
        assert_eq!(v.len(), 1);
    }
}
