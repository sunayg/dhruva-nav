// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_core::{Bounds, LatLon};
use dhruva_s52::instruction::{self, Parsed};
use dhruva_s52::{
    CellContext, DisplayCategory, Instruction, Library, LineKind, Rotation, S52Settings, portray,
    select_lookup,
};
use dhruva_s57::{Feature, Geometry, Prim};
use std::collections::BTreeMap;

fn feature(class: &str, prim: Prim, attrs: &[(&str, &str)]) -> Feature {
    let p = LatLon {
        lat: 50.0,
        lon: -1.0,
    };
    let geometry = match prim {
        Prim::Point => Geometry::Point(p),
        Prim::Line => Geometry::Line(vec![vec![p, p]]),
        Prim::Area => Geometry::Area(vec![vec![p, p, p, p]]),
    };
    Feature {
        class: class.to_string(),
        prim,
        attrs: attrs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        geometry,
        bounds: Bounds {
            south: 50.0,
            west: -1.0,
            north: 50.0,
            east: -1.0,
        },
        scamin: None,
        strokes: None,
        area: None,
    }
}

fn run(f: &Feature, s: &S52Settings) -> Vec<(Instruction, u8)> {
    portray(f, Library::builtin(), s, &CellContext::empty())
}

fn symbol_names(v: &[(Instruction, u8)]) -> Vec<&str> {
    v.iter()
        .filter_map(|(i, _)| match i {
            Instruction::Symbol { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

fn first_instruction(f: &Feature) -> String {
    let l = select_lookup(f, Library::builtin()).expect("a lookup");
    l.instruction.split(';').next().unwrap().to_string()
}

#[test]
fn boylat_gets_its_symbol() {
    let f = feature(
        "BOYLAT",
        Prim::Point,
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", "Fl 3")],
    );
    let out = run(&f, &S52Settings::default());
    // chartsymbols.xml: BOYLAT / Simplified / CATLAM1 COLOUR3 -> BOYLAT24.
    assert_eq!(symbol_names(&out), ["BOYLAT24"]);
}

#[test]
fn more_matches_wins() {
    let lib = Library::builtin();
    // Two conditions beat the unconditioned BOYDEF03 fallback.
    let two = feature("BOYLAT", Prim::Point, &[("CATLAM", "2"), ("COLOUR", "4")]);
    assert_eq!(first_instruction(&two), "SY(BOYLAT13)");
    // Nothing matches: the first lookup with no conditions.
    let none = feature("BOYLAT", Prim::Point, &[]);
    assert!(select_lookup(&none, lib).unwrap().attr_match.is_empty());
    assert_eq!(first_instruction(&none), "SY(BOYDEF03)");
    // COLOUR is a whole list: BOYSHP1 + "3,4,3" matches its own lookup...
    let list = feature(
        "BOYLAT",
        Prim::Point,
        &[("BOYSHP", "1"), ("COLOUR", "3,4,3")],
    );
    assert_eq!(first_instruction(&list), "SY(BOYLAT14)");
    // ...and "3,4" is not "3" nor "3,4,3": the fallback.
    let partial = feature("BOYLAT", Prim::Point, &[("COLOUR", "3,4")]);
    assert!(select_lookup(&partial, lib).unwrap().attr_match.is_empty());
}

#[test]
fn ties_go_to_the_earlier_lookup() {
    // BOYSHP1+COLOUR3 and CATLAM1+COLOUR3 both match with two conditions;
    // BOYSHP1+COLOUR3 comes first in the file.
    let f = feature(
        "BOYLAT",
        Prim::Point,
        &[("BOYSHP", "1"), ("CATLAM", "1"), ("COLOUR", "3")],
    );
    assert_eq!(first_instruction(&f), "SY(BOYLAT14)");
}

#[test]
fn absent_and_present_conditions() {
    let lib = Library::builtin();
    // DEPARE / Plain, first entry: DRVAL1? DRVAL2? (both unknown).
    let unknown = feature("DEPARE", Prim::Area, &[]);
    let l = select_lookup(&unknown, lib).unwrap();
    assert_eq!(l.attr_match.len(), 2);
    assert!(l.instruction.contains("NODTA"), "{}", l.instruction);
    // With depths present the fallback (CS(DEPARE..)) is chosen instead.
    let known = feature("DEPARE", Prim::Area, &[("DRVAL1", "2"), ("DRVAL2", "5")]);
    assert!(select_lookup(&known, lib).unwrap().attr_match.is_empty());
    // An empty attribute value counts as absent.
    let empty = feature("DEPARE", Prim::Area, &[("DRVAL1", " "), ("DRVAL2", "")]);
    assert_eq!(select_lookup(&empty, lib).unwrap().attr_match.len(), 2);
    // Bare acronym (TSSLPT: ORIENT) needs the attribute present.
    let without = feature("TSSLPT", Prim::Area, &[]);
    assert!(select_lookup(&without, lib).is_none_or(|l| l.attr_match.is_empty()));
    let with = feature("TSSLPT", Prim::Area, &[("ORIENT", "45")]);
    assert_eq!(select_lookup(&with, lib).unwrap().attr_match.len(), 1);
}

#[test]
fn other_category_hidden_in_standard() {
    let f = feature("AIRARE", Prim::Point, &[]);
    let std = S52Settings::default();
    assert!(run(&f, &std).is_empty());
    let all = S52Settings {
        category: DisplayCategory::Other,
        ..std
    };
    assert_eq!(symbol_names(&run(&f, &all)), ["AIRARE02"]);
}

#[test]
fn text_off_drops_text() {
    let f = feature(
        "BOYLAT",
        Prim::Point,
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", "Fl 3")],
    );
    let on = run(&f, &S52Settings::default());
    assert!(
        on.iter()
            .any(|(i, _)| matches!(i, Instruction::Text { .. }))
    );
    let off = run(
        &f,
        &S52Settings {
            text: false,
            ..S52Settings::default()
        },
    );
    assert!(
        !off.iter()
            .any(|(i, _)| matches!(i, Instruction::Text { .. }))
    );
    assert_eq!(symbol_names(&off), ["BOYLAT24"]);
}

#[test]
fn settings_validate_order() {
    let bad = S52Settings {
        shallow_m: 4.0,
        safety_m: 3.0,
        ..S52Settings::default()
    };
    assert!(bad.validate().is_err());
    assert!(S52Settings::default().validate().is_ok());
    let big = S52Settings {
        deep_m: 1001.0,
        ..S52Settings::default()
    };
    assert!(big.validate().is_err());
    let neg = S52Settings {
        shallow_m: -1.0,
        ..S52Settings::default()
    };
    assert!(neg.validate().is_err());
    let nan = S52Settings {
        safety_m: f64::NAN,
        ..S52Settings::default()
    };
    assert!(nan.validate().is_err());
    let d = S52Settings::default();
    assert_eq!(
        (d.shallow_m, d.safety_m, d.deep_m, d.category, d.text),
        (2.0, 3.0, 6.0, DisplayCategory::Standard, true)
    );
}

#[test]
fn te_formats_attribute() {
    let f = feature(
        "BOYLAT",
        Prim::Point,
        &[("CATLAM", "1"), ("COLOUR", "3"), ("OBJNAM", "Fl 3")],
    );
    let out = run(&f, &S52Settings::default());
    // TE('%s','OBJNAM',2,1,2,'15110',-1,-1,CHBLK,21)
    let Some(Instruction::Text {
        text,
        hjust,
        vjust,
        space,
        body_pt,
        colour,
        offset_body,
        group,
    }) = out
        .iter()
        .map(|(i, _)| i.clone())
        .find(|i| matches!(i, Instruction::Text { .. }))
    else {
        panic!("no text in {out:?}");
    };
    assert_eq!(text, "Fl 3");
    assert_eq!((hjust, vjust, space), (2, 1, 2));
    // The CHARS body size in points, and the offsets in body sizes, as
    // written: the builder sizes them (ruling R31).
    assert_eq!(body_pt, 10.0);
    assert_eq!(colour, "CHBLK");
    assert_eq!(offset_body, [-1.0, -1.0]);
    assert_eq!(group, 21);
    // No OBJNAM: no text.
    let g = feature("BOYLAT", Prim::Point, &[("CATLAM", "1"), ("COLOUR", "3")]);
    assert!(
        !run(&g, &S52Settings::default())
            .iter()
            .any(|(i, _)| matches!(i, Instruction::Text { .. }))
    );
}

#[test]
fn te_numeric_formats() {
    let t = |fmt: &str, attr: &str, attrs: &[(&str, &str)]| -> Option<String> {
        let f = feature("X", Prim::Point, attrs);
        let s = format!("TE('{fmt}','{attr}',3,1,2,'15110',1,0,CHBLK,11)");
        match instruction::parse(&s).pop() {
            Some(Parsed::Text(spec)) => spec.resolve(&f).and_then(|i| match i {
                Instruction::Text { text, .. } => Some(text),
                _ => None,
            }),
            other => panic!("{s}: {other:?}"),
        }
    };
    assert_eq!(
        t("clr cl %4.1lf", "VERCCL", &[("VERCCL", "12.3")]).as_deref(),
        Some("clr cl 12.3")
    );
    assert_eq!(
        t("%4.1lf kn", "CURVEL", &[("CURVEL", "2")]).as_deref(),
        Some(" 2.0 kn")
    );
    assert_eq!(
        t("%03.0lf deg", "ORIENT", &[("ORIENT", "45")]).as_deref(),
        Some("045 deg")
    );
    assert_eq!(
        t("%s %s", "A,B", &[("A", "x"), ("B", "y")]).as_deref(),
        Some("x y")
    );
    assert_eq!(t("%d m", "A", &[("A", "7")]).as_deref(), Some("7 m"));
    assert_eq!(t("100%% %s", "A", &[("A", "x")]).as_deref(), Some("100% x"));
    assert_eq!(t("%4.1lf", "A", &[("A", "abc")]), None);
    assert_eq!(t("%4.1lf", "A", &[]), None);
}

#[test]
fn parses_every_instruction_form() {
    use Instruction as I;
    let p = |s: &str| -> Vec<Instruction> {
        instruction::parse(s)
            .into_iter()
            .map(|x| match x {
                Parsed::Instr(i) => i,
                other => panic!("{s}: {other:?}"),
            })
            .collect()
    };
    assert_eq!(
        p("SY(BOYLAT14)"),
        [I::Symbol {
            name: "BOYLAT14".into(),
            rotation: Rotation::None
        }]
    );
    assert_eq!(
        p("SY(TSSLPT51,ORIENT)"),
        [I::Symbol {
            name: "TSSLPT51".into(),
            rotation: Rotation::Attribute("ORIENT".into())
        }]
    );
    assert_eq!(
        p("SY(ARROW,90)"),
        [I::Symbol {
            name: "ARROW".into(),
            rotation: Rotation::Degrees(90.0)
        }]
    );
    assert_eq!(
        p("LS(DASH,2,CHMGF);LS(SOLD,1,CHBLK);LS(DOTT,1,CHBLK)"),
        [
            I::Line {
                style: LineKind::Dashed,
                width_units: 2.0,
                colour: "CHMGF".into()
            },
            I::Line {
                style: LineKind::Solid,
                width_units: 1.0,
                colour: "CHBLK".into()
            },
            I::Line {
                style: LineKind::Dotted,
                width_units: 1.0,
                colour: "CHBLK".into()
            }
        ]
    );
    assert_eq!(
        p("LC(LOWACC41)"),
        [I::ComplexLine {
            style: "LOWACC41".into()
        }]
    );
    assert_eq!(
        p("AC(DEPVS);AC(CHGRF,3)"),
        [
            I::AreaFill {
                colour: "DEPVS".into(),
                transparency: 0
            },
            I::AreaFill {
                colour: "CHGRF".into(),
                transparency: 75
            }
        ]
    );
    assert_eq!(
        p("AP(PRTSUR01)"),
        [I::AreaPattern {
            name: "PRTSUR01".into()
        }]
    );
    assert!(matches!(
        instruction::parse("CS(DEPARE03)").as_slice(),
        [Parsed::Cs(n)] if n == "DEPARE03"
    ));
    assert!(matches!(
        instruction::parse("CS(QUAPOS01;TX(OBJNAM,1,2,3,'15118',-1,-1,CHBLK,26))").as_slice(),
        [Parsed::Cs(n)] if n == "QUAPOS01"
    ));
    assert!(matches!(
        instruction::parse("TX($TXSTR,$JUSTH=3,$JUSTV=1,$SPACE=2,'15110',0,0,CHBLK,27)").as_slice(),
        [Parsed::Text(_)]
    ));
    for bad in [
        "XX(1)",
        "SY(",
        "LS(SOLD,x,CHBLK)",
        "TE('%s',OBJNAM)",
        "garbage",
        "TX(A,1,2)",
    ] {
        assert!(
            matches!(instruction::parse(bad).as_slice(), [Parsed::Unparsed(_)]),
            "{bad}"
        );
    }
    assert!(instruction::parse("").is_empty());
}

#[test]
fn cs_is_expanded() {
    let f = feature("DEPARE", Prim::Area, &[("DRVAL1", "2"), ("DRVAL2", "5")]);
    let out = run(&f, &S52Settings::default());
    assert!(!symbol_names(&out).contains(&"QUESMRK1"), "{out:?}");
    assert!(
        out.iter()
            .any(|(i, _)| matches!(i, Instruction::AreaFill { colour, .. } if colour == "DEPMS")),
        "{out:?}"
    );
}

#[test]
fn foul_obstruction_draws_pattern_and_edge_once() {
    // chartsymbols.xml lists `CS(OBSTRN04);AP(FOULAR01);LS(DOTT,2,CHBLK)`
    // for CATOBS 6 areas, and OBSTRN04 itself returns the same pattern and
    // edge. OpenCPN draws nothing after a CS that returned rules
    // (s52plib.cpp:7722 and :9971), so each is drawn once.
    let f = feature("OBSTRN", Prim::Area, &[("WATLEV", "3"), ("CATOBS", "6")]);
    let all = S52Settings {
        category: DisplayCategory::Other,
        ..S52Settings::default()
    };
    let out = run(&f, &all);
    let patterns = out
        .iter()
        .filter(|(i, _)| matches!(i, Instruction::AreaPattern { name } if name == "FOULAR01"))
        .count();
    let edges = out
        .iter()
        .filter(|(i, _)| matches!(i, Instruction::Line { .. }))
        .count();
    assert_eq!((patterns, edges), (1, 1), "{out:?}");
}

#[test]
fn rules_before_cs_still_drawn() {
    // `LC(NAVARE51);CS(RESTRN01)`: what comes before the CS stays.
    let lib = Library::builtin();
    let l = lib
        .all_lookups()
        .find(|l| l.instruction == "LC(NAVARE51);CS(RESTRN01)")
        .expect("lookup");
    let f = feature(&l.class, l.prim, &[]);
    let out = dhruva_s52::portray_lookup(
        &f,
        l,
        &S52Settings {
            category: DisplayCategory::Other,
            ..S52Settings::default()
        },
        &CellContext::empty(),
    );
    assert!(
        out.iter()
            .any(|(i, _)| matches!(i, Instruction::ComplexLine { style } if style == "NAVARE51")),
        "{out:?}"
    );
}

#[test]
fn rotation_attribute_is_resolved() {
    let f = feature("TSSLPT", Prim::Area, &[("ORIENT", "45")]);
    let out = run(&f, &S52Settings::default());
    assert!(
        out.iter().any(|(i, _)| matches!(
            i,
            Instruction::Symbol { name, rotation: Rotation::Degrees(d) }
                if name == "TSSLPT51" && *d == 45.0
        )),
        "{out:?}"
    );
}

#[test]
fn priority_comes_with_instruction() {
    let f = feature("BOYLAT", Prim::Point, &[("CATLAM", "1"), ("COLOUR", "3")]);
    let l = select_lookup(&f, Library::builtin()).unwrap();
    let out = run(&f, &S52Settings::default());
    assert!(!out.is_empty());
    assert!(out.iter().all(|(_, p)| *p == l.priority));
}

#[test]
#[ignore = "needs DHRUVA_TEST_ENC"]
fn portrays_every_feature_of_real_cells() {
    use dhruva_s57::S57Cell;
    let root = std::env::var("DHRUVA_TEST_ENC").expect("DHRUVA_TEST_ENC");
    let lib = Library::builtin();
    let s = S52Settings {
        category: DisplayCategory::Other,
        ..S52Settings::default()
    };
    let (mut total, mut bad, mut cs, mut features, mut unmatched) = (0usize, 0usize, 0usize, 0, 0);
    let mut forms: BTreeMap<String, usize> = BTreeMap::new();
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
        let cell = S57Cell::open(&path).unwrap();
        for f in &cell.features {
            features += 1;
            let _ = portray(f, lib, &s, &CellContext::empty());
            let Some(l) = select_lookup(f, lib) else {
                unmatched += 1;
                continue;
            };
            for p in instruction::parse(&l.instruction) {
                match p {
                    Parsed::Cs(_) => cs += 1,
                    Parsed::Unparsed(t) => {
                        total += 1;
                        bad += 1;
                        *forms.entry(t).or_default() += 1;
                    }
                    _ => total += 1,
                }
            }
        }
    }
    println!(
        "features {features}, unmatched {unmatched}, non-CS instructions {total}, CS {cs}, unparsed {bad}"
    );
    for (f, n) in &forms {
        println!("unparsed form {f:?}: {n}");
    }
    assert!(features > 0);
    assert!(bad * 20 < total.max(1), "{bad} of {total} unparsed");
}

#[test]
fn four_digit_chars_gives_body_size() {
    // chartsymbols.xml has 72 TX with CHARS '1508': body size 08 points.
    let p = instruction::parse("TX(OBJNAM,3,2,2,'1508',1,-1,CHBLK,26)");
    let [Parsed::Text(spec)] = p.as_slice() else {
        panic!("{p:?}");
    };
    let f = feature("X", Prim::Point, &[("OBJNAM", "Quay")]);
    let Some(Instruction::Text {
        body_pt,
        offset_body,
        ..
    }) = spec.resolve(&f)
    else {
        panic!("no text");
    };
    assert_eq!(body_pt, 8.0);
    assert_eq!(offset_body, [1.0, -1.0]);
}

#[test]
fn every_library_instruction_parses() {
    let mut bad = Vec::new();
    for l in Library::builtin().all_lookups() {
        for p in instruction::parse(&l.instruction) {
            if let Parsed::Unparsed(t) = p {
                bad.push(format!("{} {:?}: {t}", l.class, l.table));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} unparsed, e.g. {:?}",
        bad.len(),
        &bad[..bad.len().min(5)]
    );
}

#[test]
fn dollar_attribute_matches() {
    let lib = Library::builtin();
    // `$AREAS` / Plain, `$SCODEBACKGROUND`: the attribute `$SCODE` is
    // "BACKGROUND".
    let f = feature("$AREAS", Prim::Area, &[("$SCODE", "BACKGROUND")]);
    let l = select_lookup(&f, lib).expect("a $AREAS lookup");
    assert_eq!(
        l.attr_match,
        [("$SCODE".to_string(), "BACKGROUND".to_string())]
    );
    assert!(l.instruction.contains("NODTA"), "{}", l.instruction);
    // Another value picks another lookup; an absent one picks none.
    let f = feature("$AREAS", Prim::Area, &[("$SCODE", "CHCRDEL1")]);
    assert_ne!(select_lookup(&f, lib).unwrap().instruction, l.instruction);
    let bare = select_lookup(&feature("$AREAS", Prim::Area, &[]), lib);
    assert!(bare.is_none_or(|b| b.instruction != l.instruction));
    // `$LINES` too.
    let f = feature("$LINES", Prim::Line, &[("$SCODE", "CHCRDEL1")]);
    assert_eq!(select_lookup(&f, lib).unwrap().instruction, "LC(CHCRDEL1)");
}

#[test]
fn cm93_texto_found_in_lookups() {
    let lib = Library::builtin();
    // Lower-case classes are found as written.
    let f = feature("_texto", Prim::Point, &[]);
    let l = select_lookup(&f, lib).expect("a _texto lookup");
    assert!(l.instruction.contains("_texta"), "{}", l.instruction);
    let f = feature(
        "_slgto",
        Prim::Point,
        &[("BOYSHP", "1"), ("COLOUR", "3"), ("OBJNAM", "x")],
    );
    assert!(
        select_lookup(&f, lib)
            .unwrap()
            .instruction
            .starts_with("SY(BOYCON60)")
    );
    // And with the wrong case they are not.
    assert!(select_lookup(&feature("_TEXTO", Prim::Point, &[]), lib).is_none());
}
