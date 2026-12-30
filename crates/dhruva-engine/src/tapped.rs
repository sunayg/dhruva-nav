// SPDX-License-Identifier: GPL-3.0-or-later

//! What the sheet of a tapped chart object needs, worked out from the cell:
//! the light of a buoy or beacon (a separate S-57 object at its place), the
//! depth there, and which object the tap was for. Where the chart does not
//! say, neither does this.

use crate::engine::{ChartObject, DepthRange};
use dhruva_core::{Bounds, LatLon};
use dhruva_s52::{is_major_light, light_description};
use dhruva_s57::{Feature, Geometry, Prim};

/// How far apart two points may be and still be one place, degrees (about
/// 0.1 m): S-57 puts a light on the same node as its buoy.
const SAME_PLACE_DEG: f64 = 1e-6;

/// The box round `p` to look for the lights of its place in.
pub(crate) fn same_place(p: LatLon) -> Bounds {
    Bounds {
        south: p.lat - SAME_PLACE_DEG,
        west: p.lon - SAME_PLACE_DEG,
        north: p.lat + SAME_PLACE_DEG,
        east: p.lon + SAME_PLACE_DEG,
    }
}

/// The light lines of the lights at the place of point feature `f`, from
/// `near` (the features around it). Empty for an unlit object.
pub(crate) fn light_lines<'a>(f: &Feature, near: impl Iterator<Item = &'a Feature>) -> Vec<String> {
    let Geometry::Point(at) = f.geometry else {
        return Vec::new();
    };
    let mut lines: Vec<String> = Vec::new();
    for light in near.filter(|l| l.class == "LIGHTS") {
        let Geometry::Point(p) = light.geometry else {
            continue;
        };
        if (p.lat - at.lat).abs() > SAME_PLACE_DEG || (p.lon - at.lon).abs() > SAME_PLACE_DEG {
            continue;
        }
        if let Some(line) = light_description(light)
            && !lines.contains(&line)
        {
            lines.push(line);
        }
    }
    lines
}

/// Whether a light known to reach 10 nm or more stands at the place of point
/// feature `f`; `near` as for [`light_lines`].
pub(crate) fn at_lighthouse<'a>(f: &Feature, mut near: impl Iterator<Item = &'a Feature>) -> bool {
    let Geometry::Point(at) = f.geometry else {
        return false;
    };
    near.any(|l| {
        is_major_light(l)
            && matches!(l.geometry, Geometry::Point(p)
                if (p.lat - at.lat).abs() <= SAME_PLACE_DEG
                    && (p.lon - at.lon).abs() <= SAME_PLACE_DEG)
    })
}

/// What a person calls an object of this class: `Red buoy`, or else the
/// readable class name.
pub(crate) fn kind(f: &Feature, class_name: &str) -> String {
    let noun = match f.class.get(..3) {
        Some("BOY") => "buoy",
        Some("BCN") => "beacon",
        _ => return class_name.to_string(),
    };
    // One colour only: a banded or striped mark is not named by one.
    let colour = match f.attrs.get("COLOUR").map(|c| c.trim()) {
        Some("1") => "White",
        Some("2") => "Black",
        Some("3") => "Red",
        Some("4") => "Green",
        Some("6") => "Yellow",
        _ => {
            return match noun {
                "buoy" => "Buoy".to_string(),
                _ => "Beacon".to_string(),
            };
        }
    };
    format!("{colour} {noun}")
}

/// A depth attribute in metres; `None` when absent or not a finite number.
pub(crate) fn metres(f: &Feature, attr: &str) -> Option<f64> {
    f.attrs
        .get(attr)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// Whether an object of this class is told whatever the tap was for.
pub(crate) fn is_notice(class: &str) -> bool {
    matches!(class, "WRECKS" | "UWTROC" | "OBSTRN" | "CTNARE" | "RESARE")
}

/// How much the tap is for `o`, smallest first; `None` for what only says
/// what the water or the chart is like.
fn rank(o: &ChartObject) -> Option<u8> {
    match o.class.as_str() {
        c if c.starts_with("BOY") || c.starts_with("BCN") => Some(0),
        "WRECKS" | "UWTROC" | "OBSTRN" => Some(1),
        "LIGHTS" => Some(2),
        "SOUNDG" => None,
        "BRIDGE" | "CBLOHD" | "PIPOHD" => Some(4),
        c if o.prim == Prim::Point && !is_meta(c) => Some(3),
        _ => None,
    }
}

/// Whether `o` is the rock (or other danger) a lighthouse stands on: a tap
/// there is for the lighthouse, if its light is among the tapped `objects`.
/// A danger beside it still comes first.
fn under_lighthouse(o: &ChartObject, objects: &[ChartObject]) -> bool {
    o.lighthouse
        && objects.iter().any(|l| l.lighthouse && l.class == "LIGHTS")
        && matches!(o.class.as_str(), "WRECKS" | "UWTROC" | "OBSTRN")
}

/// Whether the class is about the chart and not about the place.
fn is_meta(class: &str) -> bool {
    ["M_", "C_", "$", "_"].iter().any(|p| class.starts_with(p))
}

/// Whether the tap was on something drawn: an object [`rank`] would choose,
/// not land, a depth area or what the chart says about itself.
pub(crate) fn on_object(objects: &[ChartObject]) -> bool {
    objects.iter().any(|o| rank(o).is_some())
}

/// The index of the object the tap was for, and the depth there.
pub(crate) fn main_and_depth(objects: &[ChartObject]) -> (Option<usize>, Option<DepthRange>) {
    let main = objects
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            Some((
                if under_lighthouse(o, objects) {
                    3
                } else {
                    rank(o)?
                },
                i,
            ))
        })
        .min()
        .map(|(_, i)| i);
    let sounding = objects
        .iter()
        .filter(|o| o.class == "SOUNDG")
        .find_map(|o| o.sounding_m);
    // A tap on a sounding itself; beside a buoy, its number is not the
    // depth at the buoy.
    let tapped = sounding.filter(|_| main.is_none()).map(|m| DepthRange {
        min_m: m,
        max_m: Some(m),
    });
    let depth = tapped.or_else(|| {
        objects
            .iter()
            .filter(|o| matches!(o.class.as_str(), "DEPARE" | "DRGARE"))
            .filter_map(|o| {
                let min_m = o.depth_min_m?;
                let max_m = o.depth_max_m.filter(|max_m| *max_m >= min_m);
                Some(DepthRange { min_m, max_m })
            })
            .min_by(|a, b| a.min_m.total_cmp(&b.min_m))
    });
    // Nothing to title the sheet with: the first thing that is about the
    // place.
    let main = main.or_else(|| {
        depth
            .is_none()
            .then(|| objects.iter().position(|o| !is_meta(&o.class)).unwrap_or(0))
    });
    (main.filter(|i| *i < objects.len()), depth)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn feature(class: &str, at: (f64, f64), attrs: &[(&str, &str)]) -> Feature {
        let p = LatLon {
            lat: at.0,
            lon: at.1,
        };
        Feature {
            class: class.into(),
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

    const AT: (f64, f64) = (41.46, -71.39);

    fn object(class: &str, prim: Prim) -> ChartObject {
        ChartObject {
            class: class.into(),
            class_name: class.into(),
            kind: class.into(),
            name: None,
            prim,
            attributes: Vec::new(),
            text: None,
            area: None,
            light_lines: Vec::new(),
            lighthouse: false,
            depth_min_m: None,
            depth_max_m: None,
            sounding_m: None,
            notice: false,
        }
    }

    fn depare(min_m: Option<f64>, max_m: Option<f64>) -> ChartObject {
        ChartObject {
            depth_min_m: min_m,
            depth_max_m: max_m,
            ..object("DEPARE", Prim::Area)
        }
    }

    fn sounding(m: f64) -> ChartObject {
        ChartObject {
            sounding_m: Some(m),
            ..object("SOUNDG", Prim::Point)
        }
    }

    fn range(min_m: f64, max_m: Option<f64>) -> Option<DepthRange> {
        Some(DepthRange { min_m, max_m })
    }

    #[test]
    fn a_buoys_lights_are_those_at_its_place() {
        let buoy = feature("BOYLAT", AT, &[]);
        let sector = |from, to, colour| {
            feature(
                "LIGHTS",
                AT,
                &[
                    ("LITCHR", "2"),
                    ("COLOUR", colour),
                    ("SECTR1", from),
                    ("SECTR2", to),
                ],
            )
        };
        let near = [
            buoy.clone(),
            sector("0", "90", "3"),
            sector("90", "180", "4"),
            // The same light twice says nothing more.
            sector("90", "180", "4"),
            // Another buoy's light, a little way off.
            feature("LIGHTS", (AT.0 + 0.0001, AT.1), &[("LITCHR", "4")]),
        ];
        assert_eq!(
            light_lines(&buoy, near.iter()),
            ["Fl R, seen on 000°–090°", "Fl G, seen on 090°–180°"]
        );
    }

    #[test]
    fn an_unlit_buoy_and_an_empty_light_have_no_line() {
        let buoy = feature("BOYLAT", AT, &[]);
        assert!(light_lines(&buoy, [buoy.clone()].iter()).is_empty());
        let empty = feature("LIGHTS", AT, &[]);
        assert!(light_lines(&buoy, [empty].iter()).is_empty());
    }

    #[test]
    fn kinds() {
        let k = |class, colour: &str| {
            let attrs = [("COLOUR", colour)];
            kind(&feature(class, AT, &attrs), "Class")
        };
        assert_eq!(k("BOYLAT", "3"), "Red buoy");
        assert_eq!(k("BOYSPP", "6"), "Yellow buoy");
        assert_eq!(k("BCNLAT", "4"), "Green beacon");
        // Two colours, none or bad data: not guessed.
        assert_eq!(k("BOYCAR", "2,6"), "Buoy");
        assert_eq!(k("BOYLAT", "x"), "Buoy");
        assert_eq!(k("WRECKS", "3"), "Class");
    }

    #[test]
    fn dangers_and_rules_are_notices() {
        for c in ["WRECKS", "UWTROC", "OBSTRN", "CTNARE", "RESARE"] {
            assert!(is_notice(c), "{c}");
        }
        for c in ["BOYLAT", "DEPARE", "LIGHTS", "SEAARE"] {
            assert!(!is_notice(c), "{c}");
        }
    }

    #[test]
    fn metres_reads_only_numbers() {
        let f = feature(
            "DEPARE",
            AT,
            &[("A", " 5.5 "), ("B", ""), ("C", "NaN"), ("D", "five")],
        );
        assert_eq!(metres(&f, "A"), Some(5.5));
        for a in ["B", "C", "D", "E"] {
            assert_eq!(metres(&f, a), None, "{a}");
        }
    }

    #[test]
    fn a_buoy_comes_before_a_wreck_and_its_light() {
        let objects = [
            object("LIGHTS", Prim::Point),
            object("WRECKS", Prim::Point),
            object("BOYLAT", Prim::Point),
            depare(Some(6.0), Some(10.0)),
        ];
        assert_eq!(main_and_depth(&objects), (Some(2), range(6.0, Some(10.0))));
    }

    #[test]
    fn a_lighthouse_comes_before_the_rock_it_stands_on_only() {
        let rock = feature("UWTROC", AT, &[]);
        let light = |at, range| feature("LIGHTS", at, &[("VALNMR", range), ("LITCHR", "2")]);
        assert!(at_lighthouse(&rock, [light(AT, "23")].iter()));
        assert!(!at_lighthouse(
            &rock,
            [light((AT.0 + 0.0001, AT.1), "23")].iter()
        ));
        for range in ["9", "", "x"] {
            assert!(
                !at_lighthouse(&rock, [light(AT, range)].iter()),
                "{range:?}"
            );
        }
        let at = |class| ChartObject {
            lighthouse: true,
            ..object(class, Prim::Point)
        };
        let own = [at("UWTROC"), at("TOWERS"), at("LIGHTS")];
        assert_eq!(main_and_depth(&own).0, Some(2));
        // A wreck beside it, and a buoy, still come first.
        let beside = [at("UWTROC"), at("LIGHTS"), object("WRECKS", Prim::Point)];
        assert_eq!(main_and_depth(&beside).0, Some(2));
        let buoy = [at("UWTROC"), at("LIGHTS"), object("BOYLAT", Prim::Point)];
        assert_eq!(main_and_depth(&buoy).0, Some(2));
        // The light is not shown: the rock is what was tapped.
        let hidden = [at("TOWERS"), object("LIGHTS", Prim::Point), at("UWTROC")];
        assert_eq!(main_and_depth(&hidden).0, Some(2));
        // The rock is still told.
        assert!(is_notice("UWTROC"));
    }

    #[test]
    fn open_water_has_no_main_object() {
        let objects = [
            object("SEAARE", Prim::Area),
            object("RESARE", Prim::Area),
            object("DEPCNT", Prim::Line),
            depare(Some(10.0), Some(20.0)),
        ];
        assert_eq!(main_and_depth(&objects), (None, range(10.0, Some(20.0))));
    }

    #[test]
    fn a_tapped_sounding_is_the_depth() {
        let objects = [sounding(7.5), depare(Some(5.0), Some(10.0))];
        assert_eq!(main_and_depth(&objects), (None, range(7.5, Some(7.5))));
    }

    #[test]
    fn a_sounding_beside_a_buoy_is_not_the_depth_at_the_buoy() {
        let objects = [object("BOYLAT", Prim::Point), sounding(7.5)];
        assert_eq!(main_and_depth(&objects), (Some(0), None));
    }

    #[test]
    fn the_shallower_of_two_depth_areas_is_shown() {
        let objects = [depare(Some(5.0), Some(10.0)), depare(Some(2.0), None)];
        assert_eq!(main_and_depth(&objects).1, range(2.0, None));
    }

    #[test]
    fn a_tap_on_something_drawn_is_on_an_object() {
        let depth = depare(Some(5.0), Some(10.0));
        assert!(on_object(&[object("BOYLAT", Prim::Point), depth.clone()]));
        assert!(on_object(&[object("WRECKS", Prim::Area)]));
        assert!(on_object(&[object("BRIDGE", Prim::Line)]));
        for only in [
            object("LNDARE", Prim::Area),
            object("RESARE", Prim::Area),
            object("M_QUAL", Prim::Area),
            sounding(7.5),
            depth,
        ] {
            assert!(!on_object(std::slice::from_ref(&only)), "{}", only.class);
        }
        assert!(!on_object(&[]));
    }

    #[test]
    fn an_unknown_depth_leaves_a_title() {
        let land = [object("M_QUAL", Prim::Area), object("LNDARE", Prim::Area)];
        assert_eq!(main_and_depth(&land), (Some(1), None));
        let water = [depare(None, None)];
        assert_eq!(main_and_depth(&water), (Some(0), None));
        assert_eq!(main_and_depth(&[]), (None, None));
    }
}
