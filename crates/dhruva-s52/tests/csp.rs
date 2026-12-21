// SPDX-License-Identifier: GPL-3.0-or-later

//! Conditional symbology procedures (ported from OpenCPN's s52cnsy.cpp).

use dhruva_core::{Bounds, LatLon};
use dhruva_s52::instruction::{self, Parsed};
use dhruva_s52::{
    CellContext, DisplayCategory, Instruction, Library, LineKind, Rotation, S52Settings,
    conditional, portray, sounding,
};
use dhruva_s57::{Feature, Geometry, Prim};
use std::collections::BTreeMap;

const XML: &str = include_str!("../data/chartsymbols.xml");

fn ll(lat: f64, lon: f64) -> LatLon {
    LatLon { lat, lon }
}

fn bounds_of(points: &[LatLon]) -> Bounds {
    let mut b = Bounds {
        south: f64::MAX,
        west: f64::MAX,
        north: f64::MIN,
        east: f64::MIN,
    };
    for p in points {
        b.south = b.south.min(p.lat);
        b.north = b.north.max(p.lat);
        b.west = b.west.min(p.lon);
        b.east = b.east.max(p.lon);
    }
    b
}

fn with_geometry(class: &str, geometry: Geometry, attrs: &[(&str, &str)]) -> Feature {
    let (prim, points): (Prim, Vec<LatLon>) = match &geometry {
        Geometry::Point(p) => (Prim::Point, vec![*p]),
        Geometry::Soundings(s) => (Prim::Point, s.iter().map(|(p, _)| *p).collect()),
        Geometry::Line(l) => (Prim::Line, l.concat()),
        Geometry::Area(a) => (Prim::Area, a.concat()),
    };
    Feature {
        class: class.to_string(),
        prim,
        attrs: attrs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        bounds: bounds_of(&points),
        geometry,
        scamin: None,
        strokes: None,
        area: None,
    }
}

fn point(class: &str, attrs: &[(&str, &str)]) -> Feature {
    with_geometry(class, Geometry::Point(ll(50.5, -1.5)), attrs)
}

fn line(class: &str, attrs: &[(&str, &str)]) -> Feature {
    with_geometry(
        class,
        Geometry::Line(vec![vec![ll(50.0, -2.0), ll(51.0, -1.0)]]),
        attrs,
    )
}

/// A square from (50, -2) to (51, -1); `point()` lies inside it.
fn square(class: &str, attrs: &[(&str, &str)]) -> Feature {
    let ring = vec![
        ll(50.0, -2.0),
        ll(51.0, -2.0),
        ll(51.0, -1.0),
        ll(50.0, -1.0),
        ll(50.0, -2.0),
    ];
    with_geometry(class, Geometry::Area(vec![ring]), attrs)
}

fn instrs(strings: &[String]) -> Vec<Instruction> {
    strings
        .iter()
        .flat_map(|s| instruction::parse(s))
        .map(|p| match p {
            Parsed::Instr(i) => i,
            other => panic!("not an instruction: {other:?} in {strings:?}"),
        })
        .collect()
}

fn run(name: &str, f: &Feature, s: &S52Settings, ctx: &CellContext) -> Vec<Instruction> {
    instrs(
        &conditional(name, f, s, ctx)
            .into_iter()
            .filter(|t| !t.starts_with("TX(") && !t.starts_with("TE("))
            .collect::<Vec<_>>(),
    )
}

fn symbols(v: &[Instruction]) -> Vec<&str> {
    v.iter()
        .filter_map(|i| match i {
            Instruction::Symbol { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

fn fills(v: &[Instruction]) -> Vec<&str> {
    v.iter()
        .filter_map(|i| match i {
            Instruction::AreaFill { colour, .. } => Some(colour.as_str()),
            _ => None,
        })
        .collect()
}

/// The colour reference of a symbol in chartsymbols.xml.
fn symbol_colour_ref(name: &str) -> String {
    let at = XML
        .find(&format!("<name>{name}</name>"))
        .unwrap_or_else(|| panic!("no symbol {name}"));
    let rest = &XML[at..];
    let start = rest.find("<color-ref>").unwrap() + "<color-ref>".len();
    let end = rest.find("</color-ref>").unwrap();
    rest[start..end].to_string()
}

fn empty() -> CellContext<'static> {
    CellContext::empty()
}

#[test]
fn depare_colours_by_depth() {
    let s = S52Settings::default();
    let depare = |d1: &str, d2: &str| square("DEPARE", &[("DRVAL1", d1), ("DRVAL2", d2)]);
    let fill = |f: &Feature, s: &S52Settings| {
        fills(&run("DEPARE01", f, s, &empty()))
            .first()
            .map(|c| c.to_string())
    };
    assert_eq!(fill(&depare("0", "2"), &s).as_deref(), Some("DEPVS"));
    assert_eq!(fill(&depare("3", "6"), &s).as_deref(), Some("DEPMD"));
    assert_eq!(fill(&depare("10", "20"), &s).as_deref(), Some("DEPDW"));
    let deep = S52Settings {
        safety_m: 10.0,
        deep_m: 20.0,
        ..S52Settings::default()
    };
    assert_eq!(fill(&depare("3", "6"), &deep).as_deref(), Some("DEPMS"));
    // Drying area (DRVAL1 below zero).
    assert_eq!(fill(&depare("-2", "0"), &s).as_deref(), Some("DEPIT"));
    // DEPARE02 is the same procedure, and portray reaches it.
    assert_eq!(fill(&depare("10", "20"), &s), {
        let out = run("DEPARE02", &depare("10", "20"), &s, &empty());
        fills(&out).first().map(|c| c.to_string())
    });
    let out = portray(&depare("10", "20"), Library::builtin(), &s, &empty());
    assert!(
        out.iter()
            .any(|(i, _)| matches!(i, Instruction::AreaFill { colour, .. } if colour == "DEPDW"))
    );
}

#[test]
fn dredged_area_gets_pattern_and_dashed_edge() {
    let s = S52Settings::default();
    let out = run("DEPARE02", &square("DRGARE", &[]), &s, &empty());
    // No DRVAL1: medium depth colour.
    assert_eq!(fills(&out), ["DEPMD"]);
    assert!(out.contains(&Instruction::AreaPattern {
        name: "DRGARE01".into()
    }));
    assert!(out.contains(&Instruction::Line {
        style: LineKind::Dashed,
        width_units: 1.0,
        colour: "CHGRF".into()
    }));
}

#[test]
fn safety_contour_is_bold() {
    let s = S52Settings::default();
    let safe = run(
        "DEPCNT02",
        &line("DEPCNT", &[("VALDCO", "3")]),
        &s,
        &empty(),
    );
    assert_eq!(
        safe,
        [Instruction::Line {
            style: LineKind::Solid,
            width_units: 2.0,
            colour: "DEPSC".into()
        }]
    );
    let plain = run(
        "DEPCNT02",
        &line("DEPCNT", &[("VALDCO", "5")]),
        &s,
        &empty(),
    );
    assert_eq!(
        plain,
        [Instruction::Line {
            style: LineKind::Solid,
            width_units: 1.0,
            colour: "DEPCN".into()
        }]
    );
    // Low positional accuracy: dashed.
    let poor = run(
        "DEPCNT02",
        &line("DEPCNT", &[("VALDCO", "3"), ("QUAPOS", "4")]),
        &s,
        &empty(),
    );
    assert_eq!(
        poor,
        [Instruction::Line {
            style: LineKind::Dashed,
            width_units: 2.0,
            colour: "DEPSC".into()
        }]
    );
}

#[test]
fn safety_contour_is_next_deeper_contour_of_the_cell() {
    let features = vec![
        line("DEPCNT", &[("VALDCO", "2")]),
        line("DEPCNT", &[("VALDCO", "5")]),
        line("DEPCNT", &[("VALDCO", "10")]),
    ];
    let ctx = CellContext::from_features(&features);
    let width = |f: &Feature, s: &S52Settings| match run("DEPCNT02", f, s, &ctx).as_slice() {
        [Instruction::Line { width_units, .. }] => *width_units,
        other => panic!("{other:?}"),
    };
    let s = S52Settings {
        deep_m: 30.0,
        ..S52Settings::default()
    };
    // Safety 3 m: the cell has no 3 m contour, so 5 m is the safety contour.
    assert_eq!(ctx.safety_contour_m(&s), Some(5.0));
    assert_eq!(width(&features[0], &s), 1.0);
    assert_eq!(width(&features[1], &s), 2.0);
    assert_eq!(width(&features[2], &s), 1.0);
    // A new safety depth takes effect at once.
    let s7 = S52Settings {
        safety_m: 7.0,
        ..s.clone()
    };
    assert_eq!(width(&features[1], &s7), 1.0);
    assert_eq!(width(&features[2], &s7), 2.0);
    // The next deeper contour is chosen even past the deep contour (S-52).
    let s_deep = S52Settings {
        safety_m: 3.0,
        deep_m: 4.0,
        ..S52Settings::default()
    };
    assert_eq!(ctx.safety_contour_m(&s_deep), Some(5.0));
    assert_eq!(width(&features[1], &s_deep), 2.0);
    // A line DEPARE spanning the safety depth is the safety contour.
    let depare = line("DEPARE", &[("DRVAL1", "2"), ("DRVAL2", "5")]);
    assert_eq!(width(&depare, &s), 2.0);
}

#[test]
fn safety_contour_beyond_deep_depth_is_still_shown() {
    let features = vec![
        line("DEPCNT", &[("VALDCO", "0")]),
        line("DEPCNT", &[("VALDCO", "2")]),
        line("DEPCNT", &[("VALDCO", "10")]),
        line("DEPCNT", &[("VALDCO", "20")]),
    ];
    let ctx = CellContext::from_features(&features);
    let s = S52Settings::default();
    assert_eq!(ctx.safety_contour_m(&s), Some(10.0));
    assert_eq!(
        run("DEPCNT02", &features[2], &s, &ctx),
        [Instruction::Line {
            style: LineKind::Solid,
            width_units: 2.0,
            colour: "DEPSC".into()
        }]
    );
    // No deeper contour in the cell: no safety contour.
    let shallow = &features[..2];
    let ctx = CellContext::from_features(shallow);
    assert_eq!(ctx.safety_contour_m(&s), None);
}

#[test]
fn soundg_shallow_in_bold_colour() {
    let s = S52Settings::default();
    let shallow = with_geometry(
        "SOUNDG",
        Geometry::Soundings(vec![(ll(50.5, -1.5), 2.4)]),
        &[],
    );
    let out = run("SOUNDG02", &shallow, &s, &empty());
    assert_eq!(symbols(&out), ["SOUNDS12", "SOUNDS54"]);
    for name in symbols(&out) {
        assert!(symbol_colour_ref(name).contains("SNDG2"), "{name}");
    }
    let deep = sounding(&shallow, 12.0, &s);
    let deep = instrs(&deep);
    assert_eq!(symbols(&deep), ["SOUNDG21", "SOUNDG12"]);
    for name in symbols(&deep) {
        // OpenCPN's library draws ordinary soundings in CHGRD (S-52: SNDG1).
        assert!(!symbol_colour_ref(name).contains("SNDG2"), "{name}");
    }
    // A sounding equal to the safety depth counts as shallow.
    assert_eq!(symbols(&instrs(&sounding(&shallow, 3.0, &s))), ["SOUNDS13"]);
    // Deeper values and drying heights.
    assert_eq!(
        symbols(&instrs(&sounding(&shallow, 45.0, &s))),
        ["SOUNDG14", "SOUNDG05"]
    );
    assert_eq!(
        symbols(&instrs(&sounding(&shallow, 123.0, &s))),
        ["SOUNDG21", "SOUNDG12", "SOUNDG03"]
    );
    assert_eq!(
        symbols(&instrs(&sounding(&shallow, -1.5, &s))),
        ["SOUNDS11", "SOUNDS55", "SOUNDSA1"]
    );
    // Swept sounding and low accuracy.
    let swept = point("SOUNDG", &[("TECSOU", "6"), ("QUASOU", "4")]);
    assert_eq!(
        symbols(&instrs(&sounding(&swept, 12.0, &s))),
        ["SOUNDGB1", "SOUNDGC2", "SOUNDG21", "SOUNDG12"]
    );
}

#[test]
fn isolated_danger_in_safe_water() {
    let s = S52Settings::default();
    let obstrn = point("OBSTRN", &[("VALSOU", "2")]);
    let features = vec![
        square("DEPARE", &[("DRVAL1", "10"), ("DRVAL2", "20")]),
        obstrn.clone(),
    ];
    let ctx = CellContext::from_features(&features);
    let out = run("OBSTRN04", &obstrn, &s, &ctx);
    assert!(symbols(&out).contains(&"ISODGR01"), "{out:?}");
    // Through portray too (OBSTRN points with VALSOU call CS(OBSTRN04)).
    let out = portray(&obstrn, Library::builtin(), &s, &ctx);
    assert!(
        out.iter()
            .any(|(i, _)| matches!(i, Instruction::Symbol { name, .. } if name == "ISODGR01"))
    );
}

#[test]
fn isolated_danger_and_safety_contour_show_in_every_category() {
    let lib = Library::builtin();
    let base = S52Settings {
        category: DisplayCategory::Base,
        ..S52Settings::default()
    };
    let shown = |f: &Feature, ctx: &CellContext| !portray(f, lib, &base, ctx).is_empty();
    let depare = square("DEPARE", &[("DRVAL1", "10"), ("DRVAL2", "20")]);
    let obstrn = point("OBSTRN", &[("VALSOU", "2")]);
    let wreck = point("WRECKS", &[("VALSOU", "1"), ("CATWRK", "1")]);
    let safe = line("DEPCNT", &[("VALDCO", "5")]);
    let other = line("DEPCNT", &[("VALDCO", "10")]);
    let features = vec![
        depare,
        obstrn.clone(),
        wreck.clone(),
        safe.clone(),
        other.clone(),
    ];
    let ctx = CellContext::from_features(&features);
    assert!(shown(&obstrn, &ctx));
    assert!(shown(&wreck, &ctx));
    assert!(shown(&safe, &ctx));
    // Not isolated, or not the safety contour: hidden in Base as usual.
    assert!(!shown(&obstrn, &empty()));
    assert!(!shown(&wreck, &empty()));
    assert!(!shown(&other, &ctx));
    // A wreck with safe clearance (QUASOU 7) is never isolated.
    let clear = point("WRECKS", &[("VALSOU", "1"), ("QUASOU", "7")]);
    let features = vec![features[0].clone(), clear.clone()];
    assert!(!shown(&clear, &CellContext::from_features(&features)));
}

#[test]
fn danger_not_isolated_when_water_is_shallow_or_absent() {
    let s = S52Settings::default();
    let obstrn = point("OBSTRN", &[("VALSOU", "2")]);
    // Inside a shallow area: an ordinary danger with its sounding.
    let shallow = vec![square("DEPARE", &[("DRVAL1", "0"), ("DRVAL2", "2")])];
    let out = run(
        "OBSTRN04",
        &obstrn,
        &s,
        &CellContext::from_features(&shallow),
    );
    assert_eq!(symbols(&out)[0], "DANGER01");
    assert!(!symbols(&out).contains(&"ISODGR01"));
    // Outside every depth area, or with no cell at all: not isolated.
    let elsewhere = vec![with_geometry(
        "DEPARE",
        Geometry::Area(vec![vec![
            ll(10.0, 10.0),
            ll(11.0, 10.0),
            ll(11.0, 11.0),
            ll(10.0, 11.0),
            ll(10.0, 10.0),
        ]]),
        &[("DRVAL1", "10"), ("DRVAL2", "20")],
    )];
    for ctx in [CellContext::from_features(&elsewhere), empty()] {
        let out = run("OBSTRN04", &obstrn, &s, &ctx);
        assert!(!symbols(&out).contains(&"ISODGR01"), "{out:?}");
    }
    // Deeper than the safety contour: not a danger.
    let deep_rock = point("OBSTRN", &[("VALSOU", "5")]);
    let deep = vec![square("DEPARE", &[("DRVAL1", "10"), ("DRVAL2", "20")])];
    let out = run(
        "OBSTRN04",
        &deep_rock,
        &s,
        &CellContext::from_features(&deep),
    );
    assert!(!symbols(&out).contains(&"ISODGR01"), "{out:?}");
    // A danger that dries (WATLEV 1/2) gets no isolated danger symbol.
    let dries = point("OBSTRN", &[("VALSOU", "2"), ("WATLEV", "2")]);
    let ctx = CellContext::from_features(&deep);
    assert!(!symbols(&run("OBSTRN04", &dries, &s, &ctx)).contains(&"ISODGR01"));
    // A hole in the depth area is not inside it.
    let holed = vec![with_geometry(
        "DEPARE",
        Geometry::Area(vec![
            vec![
                ll(50.0, -2.0),
                ll(51.0, -2.0),
                ll(51.0, -1.0),
                ll(50.0, -1.0),
                ll(50.0, -2.0),
            ],
            vec![
                ll(50.4, -1.6),
                ll(50.4, -1.4),
                ll(50.6, -1.4),
                ll(50.6, -1.6),
                ll(50.4, -1.6),
            ],
        ]),
        &[("DRVAL1", "10"), ("DRVAL2", "20")],
    )];
    let out = run("OBSTRN04", &obstrn, &s, &CellContext::from_features(&holed));
    assert!(!symbols(&out).contains(&"ISODGR01"), "{out:?}");
}

#[test]
fn obstruction_without_depth() {
    let s = S52Settings::default();
    let rock = point("UWTROC", &[("WATLEV", "3")]);
    assert_eq!(symbols(&run("OBSTRN04", &rock, &s, &empty())), ["UWTROC03"]);
    let area = square("OBSTRN", &[("WATLEV", "1")]);
    let out = run("OBSTRN04", &area, &s, &empty());
    assert_eq!(fills(&out), ["CHBRN"]);
    // OBJNAM is shown.
    let named = point("OBSTRN", &[("OBJNAM", "Horn Rock")]);
    let texts = conditional("OBSTRN04", &named, &s, &empty());
    assert!(
        texts.iter().any(|t| t.starts_with("TX(OBJNAM")),
        "{texts:?}"
    );
    // Low accuracy position adds its symbol.
    let poor = point("OBSTRN", &[("QUAPOS", "4")]);
    assert!(symbols(&run("OBSTRN04", &poor, &s, &empty())).contains(&"QUAPOS01"));
}

#[test]
fn wreck_depth_symbol() {
    let s = S52Settings::default();
    let wreck = point("WRECKS", &[("CATWRK", "1"), ("VALSOU", "1")]);
    let out = run("WRECKS02", &wreck, &s, &empty());
    assert_eq!(symbols(&out)[0], "DANGER51");
    // Its depth is shown.
    assert!(symbols(&out).contains(&"SOUNDS11"), "{out:?}");
    // Deeper than the safety contour.
    let deep = point("WRECKS", &[("CATWRK", "1"), ("VALSOU", "8")]);
    assert_eq!(
        symbols(&run("WRECKS02", &deep, &s, &empty()))[0],
        "DANGER52"
    );
    // Through portray (the WRECKS lookup is in category Other).
    let other = S52Settings {
        category: DisplayCategory::Other,
        ..S52Settings::default()
    };
    let out = portray(&wreck, Library::builtin(), &other, &empty());
    assert!(
        out.iter()
            .any(|(i, _)| matches!(i, Instruction::Symbol { name, .. } if name == "DANGER51"))
    );
    // No depth: the symbol follows CATWRK / WATLEV.
    let dangerous = point("WRECKS", &[("CATWRK", "2"), ("WATLEV", "3")]);
    assert_eq!(
        symbols(&run("WRECKS02", &dangerous, &s, &empty())),
        ["WRECKS05"]
    );
    let showing = point("WRECKS", &[("CATWRK", "4")]);
    assert_eq!(
        symbols(&run("WRECKS02", &showing, &s, &empty())),
        ["WRECKS01"]
    );
}

#[test]
fn light_sector_arcs() {
    let s = S52Settings::default();
    let light = point(
        "LIGHTS",
        &[("SECTR1", "0"), ("SECTR2", "90"), ("COLOUR", "3")],
    );
    let out = run("LIGHTS05", &light, &s, &empty());
    let arcs: Vec<_> = out
        .iter()
        .filter_map(|i| match i {
            Instruction::Arc {
                from_deg,
                to_deg,
                colour,
                width_units,
                radius_mm,
                leg_mm,
            } => Some((
                *from_deg,
                *to_deg,
                colour.as_str(),
                *width_units,
                *radius_mm,
                *leg_mm,
            )),
            _ => None,
        })
        .collect();
    // Outline first, then the light's colour. Only the outline carries the
    // sector legs (25 mm, as OpenCPN's LIGHTS06), so they are drawn once.
    assert_eq!(
        arcs,
        [
            (0.0, 90.0, "OUTLW", 4.0, 10.0, 25.0),
            (0.0, 90.0, "LITRD", 2.0, 10.0, 0.0)
        ]
    );
    // Across north: to_deg is past 360.
    let across = point(
        "LIGHTS",
        &[
            ("SECTR1", "300"),
            ("SECTR2", "30"),
            ("COLOUR", "4"),
            ("VALNMR", "20"),
        ],
    );
    let out = run("LIGHTS06", &across, &s, &empty());
    assert!(out.contains(&Instruction::Arc {
        radius_mm: 15.0,
        from_deg: 300.0,
        to_deg: 390.0,
        colour: "LITGN".into(),
        width_units: 2.0,
        leg_mm: 0.0,
    }));
    // Obscured sector.
    let obscured = point(
        "LIGHTS",
        &[("SECTR1", "10"), ("SECTR2", "20"), ("LITVIS", "7")],
    );
    let out = run("LIGHTS06", &obscured, &s, &empty());
    let colours: Vec<_> = out
        .iter()
        .filter_map(|i| match i {
            Instruction::Arc { colour, .. } => Some(colour.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(colours, ["CHBLK", "CHBRN"]);
}

#[test]
fn light_without_sectors() {
    let s = S52Settings::default();
    // Short range: a flare at 135 degrees.
    let flare = point("LIGHTS", &[("COLOUR", "3")]);
    assert_eq!(
        run("LIGHTS06", &flare, &s, &empty()),
        [Instruction::Symbol {
            name: "LIGHTS11".into(),
            rotation: Rotation::Degrees(135.0)
        }]
    );
    // Long range: an all-round circle.
    let round = point("LIGHTS", &[("COLOUR", "4"), ("VALNMR", "12")]);
    let out = run("LIGHTS06", &round, &s, &empty());
    assert!(out.iter().any(|i| matches!(
        i,
        Instruction::Arc { from_deg, to_deg, colour, .. }
            if *from_deg == 0.0 && *to_deg == 360.0 && colour == "LITGN"
    )));
    // Floodlight.
    let flood = point("LIGHTS", &[("CATLIT", "8")]);
    assert_eq!(
        symbols(&run("LIGHTS06", &flood, &s, &empty())),
        ["LIGHTS82"]
    );
}

#[test]
fn light_description_text() {
    let s = S52Settings::default();
    let light = point(
        "LIGHTS",
        &[
            ("LITCHR", "2"),
            ("SIGGRP", "(2)"),
            ("COLOUR", "1"),
            ("SIGPER", "10"),
            ("HEIGHT", "12"),
            ("VALNMR", "8"),
        ],
    );
    let out = conditional("LIGHTS06", &light, &s, &empty());
    let tx: Vec<_> = out
        .iter()
        .flat_map(|t| instruction::parse(t))
        .filter_map(|p| match p {
            Parsed::Text(spec) => spec.resolve(&light),
            _ => None,
        })
        .collect();
    let [Instruction::Text { text, .. }] = tx.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(text, "Fl(2) W 10s 12m 8Nm");
}

#[test]
fn arc_instruction_parses() {
    let p = instruction::parse("AR(LITRD,2,300,390,15)");
    assert_eq!(
        p,
        [Parsed::Instr(Instruction::Arc {
            radius_mm: 15.0,
            from_deg: 300.0,
            to_deg: 390.0,
            colour: "LITRD".into(),
            width_units: 2.0,
            leg_mm: 0.0,
        })]
    );
    // An optional sixth argument: the sector leg length.
    let p = instruction::parse("AR(OUTLW,4,10,20,10,25)");
    assert!(matches!(
        p.as_slice(),
        [Parsed::Instr(Instruction::Arc { leg_mm, .. })] if *leg_mm == 25.0
    ));
    for bad in [
        "AR(LITRD,2,300,390)",
        "AR(LITRD,x,0,90,10)",
        "AR(LITRD,2,0,90,-1)",
        "AR(LITRD,2,0,90,10,-1)",
        "AR(LITRD,2,0,90,10,25,1)",
    ] {
        assert!(
            matches!(instruction::parse(bad).as_slice(), [Parsed::Unparsed(_)]),
            "{bad}"
        );
    }
}

#[test]
fn unknown_csp_is_question_mark() {
    let s = S52Settings::default();
    let f = point("BOYLAT", &[]);
    assert_eq!(conditional("NOSUCH01", &f, &s, &empty()), ["SY(QUESMRK1)"]);
    assert_eq!(conditional("", &f, &s, &empty()), ["SY(QUESMRK1)"]);
}

fn ls(style: LineKind, width_units: f32, colour: &str) -> Instruction {
    Instruction::Line {
        style,
        width_units,
        colour: colour.to_string(),
    }
}

fn lc(style: &str) -> Instruction {
    Instruction::ComplexLine {
        style: style.to_string(),
    }
}

fn sy(name: &str) -> Instruction {
    Instruction::Symbol {
        name: name.to_string(),
        rotation: Rotation::None,
    }
}

// `run` panics on any output that `instruction::parse` does not read as
// an instruction, so each test below also checks that every string parses.

#[test]
fn slcons_solid_and_dashed_by_quapos() {
    let s = S52Settings::default();
    let run_on = |f: &Feature| run("SLCONS03", f, &s, &empty());
    // No QUAPOS: the normal solid line.
    assert_eq!(
        run_on(&line("SLCONS", &[])),
        [ls(LineKind::Solid, 2.0, "CSTLN")]
    );
    // QUAPOS 4 (approximate): the low-accuracy line.
    assert_eq!(
        run_on(&line("SLCONS", &[("QUAPOS", "4")])),
        [lc("LOWACC01")]
    );
    // QUAPOS 1 (surveyed): OpenCPN draws nothing; here the normal line.
    assert_eq!(
        run_on(&line("SLCONS", &[("QUAPOS", "1")])),
        [ls(LineKind::Solid, 2.0, "CSTLN")]
    );
    // Ruined, wharf and water-level styles.
    assert_eq!(
        run_on(&line("SLCONS", &[("CONDTN", "2")])),
        [ls(LineKind::Dashed, 1.0, "CSTLN")]
    );
    assert_eq!(
        run_on(&line("SLCONS", &[("CATSLC", "6")])),
        [ls(LineKind::Solid, 4.0, "CSTLN")]
    );
    assert_eq!(
        run_on(&line("SLCONS", &[("WATLEV", "3")])),
        [ls(LineKind::Dashed, 2.0, "CSTLN")]
    );
    // Areas also get the cross-hatch pattern.
    assert_eq!(
        run_on(&square("SLCONS", &[])),
        [
            Instruction::AreaPattern {
                name: "CROSSX01".into()
            },
            ls(LineKind::Solid, 2.0, "CSTLN")
        ]
    );
    // Points: only a low-accuracy symbol, and nothing otherwise.
    assert_eq!(
        run_on(&point("SLCONS", &[("QUAPOS", "5")])),
        [sy("LOWACC01")]
    );
    assert!(conditional("SLCONS03", &point("SLCONS", &[]), &s, &empty()).is_empty());
}

#[test]
fn quapos_low_accuracy_point_symbol() {
    let s = S52Settings::default();
    let run_on = |f: &Feature| run("QUAPOS01", f, &s, &empty());
    assert_eq!(
        run_on(&point("LNDARE", &[("QUAPOS", "4")])),
        [sy("QUAPOS01")]
    );
    assert_eq!(
        run_on(&point("LNDARE", &[("QUAPOS", "5")])),
        [sy("QUAPOS02")]
    );
    assert_eq!(
        run_on(&point("LNDARE", &[("QUAPOS", "8")])),
        [sy("QUAPOS03")]
    );
    assert_eq!(
        run_on(&point("LNDARE", &[("QUAPOS", "3")])),
        [sy("LOWACC03")]
    );
    assert!(conditional("QUAPOS01", &point("LNDARE", &[]), &s, &empty()).is_empty());
    // Lines (QUALIN01): low accuracy, else the coastline style.
    assert_eq!(
        run_on(&line("COALNE", &[("QUAPOS", "4")])),
        [lc("LOWACC21")]
    );
    assert_eq!(
        run_on(&line("COALNE", &[])),
        [ls(LineKind::Solid, 1.0, "CSTLN")]
    );
    assert_eq!(
        run_on(&line("COALNE", &[("CONRAD", "1")])),
        [
            ls(LineKind::Solid, 3.0, "CHMGF"),
            ls(LineKind::Solid, 1.0, "CSTLN")
        ]
    );
    assert_eq!(
        run_on(&line("LNDARE", &[("CONRAD", "1")])),
        [ls(LineKind::Solid, 1.0, "CSTLN")]
    );
    // QUAPOS 1: OpenCPN draws nothing; here the normal line.
    assert_eq!(
        run_on(&line("COALNE", &[("QUAPOS", "1")])),
        [ls(LineKind::Solid, 1.0, "CSTLN")]
    );
    // The names OpenCPN gives the sub-procedures.
    assert_eq!(
        run(
            "QUALIN01",
            &line("COALNE", &[("QUAPOS", "4")]),
            &s,
            &empty()
        ),
        [lc("LOWACC21")]
    );
    assert_eq!(
        run(
            "QUAPNT01",
            &point("LNDARE", &[("QUAPOS", "4")]),
            &s,
            &empty()
        ),
        [sy("QUAPOS01")]
    );
}

#[test]
fn restrn_symbol_for_restriction() {
    // RESTRN 7 is "entry prohibited", 1 "anchoring prohibited". RESARE
    // goes through RESARE02; RESTRN01 serves other classes.
    let s = S52Settings::default();
    let run_on = |r: &str| {
        run(
            "RESTRN01",
            &square("ACHARE", &[("RESTRN", r)]),
            &s,
            &empty(),
        )
    };
    assert_eq!(run_on("7"), [sy("ENTRES51")]);
    assert_eq!(run_on("7,1"), [sy("ENTRES61")]);
    assert_eq!(run_on("8,13"), [sy("ENTRES71")]);
    assert_eq!(run_on("1"), [sy("ACHRES51")]);
    assert_eq!(run_on("2,3"), [sy("ACHRES61")]);
    assert_eq!(run_on("1,9"), [sy("ACHRES71")]);
    assert_eq!(run_on("3"), [sy("FSHRES51")]);
    assert_eq!(run_on("4,10"), [sy("FSHRES71")]);
    assert_eq!(run_on("11"), [sy("INFARE51")]);
    assert_eq!(run_on("27"), [sy("RSRDEF51")]);
    // The procedure does not look at the class.
    let resare = square("RESARE", &[("RESTRN", "7")]);
    assert_eq!(run("RESTRN01", &resare, &s, &empty()), [sy("ENTRES51")]);
    assert!(conditional("RESTRN01", &square("ACHARE", &[]), &s, &empty()).is_empty());
}

#[test]
fn resare_entry_prohibited() {
    let s = S52Settings::default();
    let dash = ls(LineKind::Dashed, 2.0, "CHMGD");
    let run_on = |a: &[(&str, &str)]| run("RESARE02", &square("RESARE", a), &s, &empty());
    // Entry prohibited.
    assert_eq!(run_on(&[("RESTRN", "7")]), [dash.clone(), sy("ENTRES51")]);
    // ... in a military area (CATREA 1, first set).
    assert_eq!(
        run_on(&[("RESTRN", "7"), ("CATREA", "1")]),
        [dash.clone(), sy("ENTRES61")]
    );
    // ... in a nature reserve (CATREA 4, second set).
    assert_eq!(
        run_on(&[("RESTRN", "8"), ("CATREA", "4")]),
        [dash.clone(), sy("ENTRES71")]
    );
    // Anchoring prohibited: OpenCPN's default here is RESTRN51.
    assert_eq!(run_on(&[("RESTRN", "1")]), [dash.clone(), sy("RESTRN51")]);
    assert_eq!(
        run_on(&[("RESTRN", "1"), ("CATREA", "22")]),
        [dash.clone(), sy("ACHRES71")]
    );
    assert_eq!(
        run_on(&[("RESTRN", "3"), ("CATREA", "9")]),
        [dash.clone(), sy("FSHRES51")]
    );
    assert_eq!(run_on(&[("RESTRN", "13")]), [dash.clone(), sy("INFARE51")]);
    // No RESTRN: by CATREA.
    assert_eq!(run_on(&[("CATREA", "1,4")]), [dash.clone(), sy("CTYARE71")]);
    assert_eq!(run_on(&[("CATREA", "8")]), [dash.clone(), sy("CTYARE51")]);
    assert_eq!(run_on(&[("CATREA", "5")]), [dash.clone(), sy("INFARE51")]);
    assert_eq!(run_on(&[]), [dash, sy("RSRDEF51")]);
}

#[test]
fn topmar_symbol_from_topshp() {
    let s = S52Settings::default();
    let topmar = point("TOPMAR", &[("TOPSHP", "1")]);
    let buoy = point("BOYLAT", &[]);
    let beacon = point("BCNLAT", &[]);
    let elsewhere = with_geometry("BOYLAT", Geometry::Point(ll(50.6, -1.5)), &[]);

    let floating = [buoy, topmar.clone()];
    let ctx = CellContext::from_features(&floating);
    assert_eq!(run("TOPMAR01", &topmar, &s, &ctx), [sy("TOPMAR02")]);
    let light_float = [point("LITFLT", &[]), topmar.clone()];
    let ctx = CellContext::from_features(&light_float);
    assert_eq!(run("TOPMAR01", &topmar, &s, &ctx), [sy("TOPMAR02")]);

    let fixed = [beacon, elsewhere, topmar.clone()];
    let ctx = CellContext::from_features(&fixed);
    assert_eq!(run("TOPMAR01", &topmar, &s, &ctx), [sy("TOPMAR22")]);
    assert_eq!(run("TOPMAR01", &topmar, &s, &empty()), [sy("TOPMAR22")]);

    // Other shapes, and the defaults.
    let shape = |t: &str| point("TOPMAR", &[("TOPSHP", t)]);
    assert_eq!(run("TOPMAR01", &shape("7"), &s, &empty()), [sy("TOPMAR85")]);
    assert_eq!(
        run("TOPMAR01", &shape("99"), &s, &empty()),
        [sy("TMARDEF1")]
    );
    let float99 = [point("BOYSPP", &[]), shape("99")];
    let ctx = CellContext::from_features(&float99);
    assert_eq!(run("TOPMAR01", &shape("99"), &s, &ctx), [sy("TMARDEF2")]);
    // No TOPSHP: OpenCPN draws the question mark.
    assert_eq!(
        run("TOPMAR01", &point("TOPMAR", &[]), &s, &empty()),
        [sy("QUESMRK1")]
    );
}

#[test]
fn datcvr_and_symins_draw_nothing() {
    let s = S52Settings::default();
    let f = square("M_COVR", &[("SYMINS", "SY(BOYLAT01)")]);
    assert!(conditional("DATCVR01", &f, &s, &empty()).is_empty());
    assert!(conditional("SYMINS01", &f, &s, &empty()).is_empty());
}

#[test]
fn bad_attribute_values_never_panic() {
    let s = S52Settings::default();
    let names = dhruva_s52::csp::PROCEDURES;
    let attrs = [
        "DRVAL1", "DRVAL2", "VALDCO", "VALSOU", "WATLEV", "CATOBS", "EXPSOU", "QUAPOS", "QUASOU",
        "TECSOU", "STATUS", "CATWRK", "CATLIT", "COLOUR", "SECTR1", "SECTR2", "VALNMR", "LITVIS",
        "LITCHR", "SIGGRP", "SIGPER", "HEIGHT", "OBJNAM", "ORIENT", "CONRAD", "CONDTN", "CATSLC",
        "RESTRN", "CATREA", "TOPSHP", "SYMINS",
    ];
    let values = [
        "",
        " ",
        "abc",
        "1,2,3",
        "1e400",
        "-1e400",
        "NaN",
        "inf",
        "-0",
        "99999999999999999999",
        "(",
        ")(",
        "'",
        "3.",
        ",",
        "-3",
    ];
    let mut features = Vec::new();
    for v in values {
        let a: Vec<(&str, &str)> = attrs.iter().map(|k| (*k, v)).collect();
        for class in [
            "DEPARE", "DRGARE", "DEPCNT", "OBSTRN", "UWTROC", "WRECKS", "LIGHTS", "SLCONS",
            "COALNE", "LNDARE", "RESARE", "ACHARE", "TOPMAR", "BOYLAT", "LITFLT",
        ] {
            features.push(point(class, &a));
            features.push(line(class, &a));
            features.push(square(class, &a));
        }
        features.push(with_geometry(
            "SOUNDG",
            Geometry::Soundings(vec![(ll(50.5, -1.5), 1e30), (ll(50.5, -1.4), f64::NAN)]),
            &a,
        ));
    }
    let ctx = CellContext::from_features(&features);
    for f in &features {
        for name in names {
            for t in conditional(name, f, &s, &ctx) {
                for p in instruction::parse(&t) {
                    assert!(!matches!(p, Parsed::Unparsed(_)), "{name}: {t}");
                }
            }
        }
        for d in [f64::NAN, f64::INFINITY, -1e9, 1e9, 0.0] {
            let _ = sounding(f, d, &s);
        }
    }
}

#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn real_cells_run_their_procedures() {
    use dhruva_s52::select_lookup;
    use dhruva_s57::open_prepared;
    let root = std::env::var("DHRUVA_TEST_ENC").expect("DHRUVA_TEST_ENC");
    let cache = std::env::temp_dir().join("dhruva-s52-csp-cells");
    std::fs::create_dir_all(&cache).unwrap();
    let lib = Library::builtin();
    let s = S52Settings {
        category: DisplayCategory::Other,
        ..S52Settings::default()
    };
    let mut calls: BTreeMap<String, usize> = BTreeMap::new();
    let mut fallbacks: BTreeMap<String, usize> = BTreeMap::new();
    // Calls whose output still holds a question mark although the
    // procedure is ported (SOUNDG02 on sounding arrays, TOPMAR01 with no
    // TOPSHP, as OpenCPN).
    let mut question_marks: BTreeMap<String, usize> = BTreeMap::new();
    let (mut cells, mut features, mut soundings, mut instructions) = (0, 0, 0, 0);
    let (mut isolated, mut safety_lines, mut arcs, mut multi_soundg) = (0, 0, 0, 0);
    let mut unparsed = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry
            .path()
            .join("ENC_ROOT")
            .join(&name)
            .join(format!("{name}.000"));
        if !path.exists() {
            continue;
        }
        cells += 1;
        let cell = open_prepared(&path, &cache).unwrap();
        let ctx = CellContext::new(&cell);
        for f in &cell.cell.features {
            features += 1;
            let out = portray(f, lib, &s, &ctx);
            instructions += out.len();
            for (i, _) in &out {
                match i {
                    Instruction::Symbol { name, .. } if name == "ISODGR01" => isolated += 1,
                    Instruction::Line { colour, .. } if colour == "DEPSC" => safety_lines += 1,
                    Instruction::Arc { .. } => arcs += 1,
                    _ => {}
                }
            }
            let Some(l) = select_lookup(f, lib) else {
                continue;
            };
            for p in instruction::parse(&l.instruction) {
                let Parsed::Cs(name) = p else { continue };
                *calls.entry(name.clone()).or_default() += 1;
                if !dhruva_s52::csp::PROCEDURES.contains(&name.as_str()) {
                    *fallbacks.entry(name.clone()).or_default() += 1;
                }
                if name == "SOUNDG02"
                    && !matches!(&f.geometry, Geometry::Soundings(v) if v.len() == 1)
                {
                    multi_soundg += 1;
                }
                let mut texts = conditional(&name, f, &s, &ctx);
                // The draw-list builder runs SNDFRM02 on each sounding.
                if let Geometry::Soundings(v) = &f.geometry {
                    for (_, depth) in v {
                        soundings += 1;
                        texts.extend(sounding(f, *depth, &s));
                    }
                }
                if dhruva_s52::csp::PROCEDURES.contains(&name.as_str())
                    && texts.iter().any(|t| t.contains("QUESMRK1"))
                {
                    *question_marks.entry(name.clone()).or_default() += 1;
                }
                for t in texts {
                    for q in instruction::parse(&t) {
                        if let Parsed::Unparsed(u) = q {
                            unparsed.push(format!("{name}: {u}"));
                        }
                    }
                }
            }
        }
    }
    println!(
        "cells {cells}, features {features}, soundings {soundings}, instructions {instructions}"
    );
    println!("isolated dangers {isolated}, safety contour lines {safety_lines}, arcs {arcs}");
    for (name, n) in &calls {
        println!("CS {name}: {n}");
    }
    for (name, n) in &fallbacks {
        println!("fallback (QUESMRK1) {name}: {n}");
    }
    println!("SOUNDG02 on a feature without exactly one sounding (QUESMRK1): {multi_soundg}");
    for (name, n) in &question_marks {
        println!("ported procedure still gave QUESMRK1, {name}: {n}");
    }
    let total: usize = calls.values().sum();
    let fallen: usize = fallbacks.values().sum();
    println!("fallbacks {fallen} of {total} CS calls");
    assert!(cells > 0);
    assert!(
        fallen * 100 < total,
        "{fallen} of {total} CS calls fall back: {fallbacks:?}"
    );
    assert!(unparsed.is_empty(), "{unparsed:?}");
}

#[test]
fn absurd_sector_draws_no_arc() {
    let s = S52Settings::default();
    for (s1, s2) in [("0", "1e39"), ("-50", "90"), ("10", "400"), ("NaN", "90")] {
        let light = point(
            "LIGHTS",
            &[
                ("SECTR1", s1),
                ("SECTR2", s2),
                ("COLOUR", "3"),
                ("LITCHR", "2"),
            ],
        );
        let out = run("LIGHTS06", &light, &s, &empty());
        assert!(
            !out.iter().any(|i| matches!(i, Instruction::Arc { .. })),
            "{s1}/{s2}: {out:?}"
        );
        assert!(
            !out.iter()
                .any(|i| matches!(i, Instruction::Symbol { name, .. } if name == "QUESMRK1")),
            "{s1}/{s2}: {out:?}"
        );
    }
}
