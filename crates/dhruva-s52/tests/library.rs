// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_core::ColourMode;
use dhruva_s52::{DisplayCategory, Library, LookupTable};
use dhruva_s57::Prim;

const MODES: [ColourMode; 3] = [ColourMode::Day, ColourMode::Dusk, ColourMode::Night];

#[test]
fn parses_colour_tables() {
    let lib = Library::builtin();
    // chartsymbols.xml: DAY_BRIGHT DEPDW r="212" g="234" b="238".
    assert_eq!(lib.colour("DEPDW", ColourMode::Day), [212, 234, 238, 255]);
    assert_eq!(lib.colour_tokens().len(), 64); // 63 of S-52, 1 of ours
    assert_eq!(lib.colour_tokens()[0], "NODTA");
    assert!(lib.colour_tokens().iter().any(|t| t == "DEPDW"));
    // Every token resolves in every mode, alpha opaque.
    for mode in MODES {
        for token in lib.colour_tokens() {
            assert_eq!(lib.colour(token, mode)[3], 255, "{token} {mode:?}");
        }
    }
}

#[test]
fn night_has_no_white() {
    let lib = Library::builtin();
    for token in lib.colour_tokens() {
        let [r, g, b, _] = lib.colour(token, ColourMode::Night);
        assert!(
            r < 180 || g < 180 || b < 180,
            "{token} is white at night: {r},{g},{b}"
        );
    }
}

#[test]
fn night_rule_scales_light_colours() {
    // A colour with all channels >= 180 is scaled so its largest is 120.
    let xml = br#"<chartsymbols><color-tables>
        <color-table name="DAY_BRIGHT"><graphics-file name="rastersymbols-day.png"/>
          <color name="AAAAA" r="200" g="220" b="240"/><color name="BBBBB" r="10" g="20" b="30"/></color-table>
        <color-table name="DUSK"><graphics-file name="rastersymbols-dusk.png"/>
          <color name="AAAAA" r="200" g="220" b="240"/><color name="BBBBB" r="10" g="20" b="30"/></color-table>
        <color-table name="NIGHT"><graphics-file name="rastersymbols-dark.png"/>
          <color name="AAAAA" r="200" g="220" b="240"/><color name="BBBBB" r="179" g="250" b="250"/></color-table>
        </color-tables><lookups/><line-styles/><patterns/><symbols/></chartsymbols>"#;
    let lib = Library::from_xml(xml).expect("parses");
    assert_eq!(lib.colour("AAAAA", ColourMode::Night), [100, 110, 120, 255]);
    assert_eq!(lib.colour("BBBBB", ColourMode::Night), [179, 250, 250, 255]);
    assert_eq!(lib.colour("AAAAA", ColourMode::Day), [200, 220, 240, 255]);
}

#[test]
fn unknown_colour_token_does_not_panic() {
    let lib = Library::builtin();
    let c = lib.colour("NOSUCH", ColourMode::Day);
    assert_eq!(c[3], 255);
}

#[test]
fn lookup_for_depare() {
    let lib = Library::builtin();
    let lups = lib.lookups("DEPARE", LookupTable::PlainBoundaries);
    assert!(!lups.is_empty());
    // File order is kept: the first Plain DEPARE entry is the one for a
    // depth area with unknown depths (DRVAL1? DRVAL2?).
    assert_eq!(
        lups[0].attr_match,
        vec![
            ("DRVAL1".to_string(), "?".to_string()),
            ("DRVAL2".to_string(), "?".to_string())
        ]
    );
    // The fallback (first entry with no attribute conditions) runs CS(DEPARE).
    let fallback = lups
        .iter()
        .find(|l| l.attr_match.is_empty())
        .expect("fallback");
    assert!(
        fallback.instruction.contains("CS(DEPARE"),
        "{}",
        fallback.instruction
    );
    assert_eq!(fallback.class, "DEPARE");
    assert_eq!(fallback.prim, Prim::Area);
    assert_eq!(fallback.table, LookupTable::PlainBoundaries);
    assert_eq!(fallback.category, DisplayCategory::Base);
    assert_eq!(fallback.priority, 1); // "Group 1"
    assert!(!fallback.radar); // "Suppressed"
    assert_eq!(fallback.group, 13030);
}

#[test]
fn lookup_fields_and_tables() {
    let lib = Library::builtin();
    // ACHARE / Plain, first entry: CATACH8, "Area 2", Standard, 26220.
    let a = &lib.lookups("ACHARE", LookupTable::PlainBoundaries)[0];
    assert_eq!(a.attr_match, vec![("CATACH".to_string(), "8".to_string())]);
    assert_eq!(a.instruction, "SY(ACHARE02);LS(DASH,2,CHMGF);CS(RESTRN01)");
    assert_eq!(a.priority, 3);
    assert_eq!(a.category, DisplayCategory::Standard);
    assert_eq!(a.group, 26220);
    for table in [
        LookupTable::Simplified,
        LookupTable::PaperChart,
        LookupTable::Lines,
        LookupTable::PlainBoundaries,
        LookupTable::SymbolizedBoundaries,
    ] {
        assert!(lib.lookup_count(table) > 0, "{table:?}");
    }
    let total: usize = [
        LookupTable::Simplified,
        LookupTable::PaperChart,
        LookupTable::Lines,
        LookupTable::PlainBoundaries,
        LookupTable::SymbolizedBoundaries,
    ]
    .iter()
    .map(|t| lib.lookup_count(*t))
    .sum();
    assert_eq!(total, 3057);
    assert!(lib.lookups("NOSUCH", LookupTable::Lines).is_empty());
}

#[test]
fn symbol_boylat_exists() {
    let lib = Library::builtin();
    let s = lib.symbol("BOYLAT13").expect("BOYLAT13");
    let [_, _, w, h] = s.atlas_rect;
    assert!(w > 0 && h > 0);
    assert!(s.size_mm[0] > 0.0 && s.size_mm[1] > 0.0);
    assert!(lib.symbol("NOSUCH01").is_none());
    assert_eq!(lib.symbols()[s.id as usize].atlas_rect, s.atlas_rect);
}

#[test]
fn symbol_geometry_matches_xml() {
    let lib = Library::builtin();
    // ACHARE02: bitmap 13x16 at (10,10), pivot (6,8); vector 402x503,
    // definition V. Drawn from the bitmap, one bitmap pixel to one logical
    // pixel (1/96 inch) as OpenCPN draws it (ruling R30).
    let px_mm = 25.4 / 96.0;
    let s = lib.symbol("ACHARE02").expect("ACHARE02");
    assert_eq!(s.atlas_rect, [10, 10, 13, 16]);
    assert_eq!(s.pivot, [6, 8]);
    assert!((s.size_mm[0] - 13.0 * px_mm).abs() < 1e-4);
    assert!((s.size_mm[1] - 16.0 * px_mm).abs() < 1e-4);
    assert!(s.rotates);
    // BCNGEN01 is defined twice; the later definition wins (as in OpenCPN):
    // bitmap 10x18 at (147,415), pivot (4,15), no vector: 10 x 18 logical px.
    let b = lib.symbol("BCNGEN01").expect("BCNGEN01");
    assert_eq!(b.atlas_rect, [147, 415, 10, 18]);
    assert_eq!(b.pivot, [4, 15]);
    assert!((b.size_mm[0] - 10.0 * px_mm).abs() < 1e-4);
    assert!((b.size_mm[1] - 18.0 * px_mm).abs() < 1e-4);
    // The later BCNGEN01 is definition R: OpenCPN never turns it.
    assert!(!b.rotates);
}

#[test]
fn raster_only_symbols_do_not_rotate() {
    let lib = Library::builtin();
    // definition R in chartsymbols.xml, used as SY(name,ORIENT).
    for name in ["NMKINF40", "NMKPRH14", "SOUNDG10"] {
        assert!(!lib.symbol(name).unwrap().rotates, "{name}");
    }
    for name in ["TSSLPT51", "DIRBOY01", "LIGHTS11", "BOYLAT13"] {
        assert!(lib.symbol(name).unwrap().rotates, "{name}");
    }
}

/// One logical pixel in millimetres (1/96 inch).
const PX_MM: f32 = 25.4 / 96.0;

#[test]
fn symbol_size_is_bitmap_pixels() {
    let lib = Library::builtin();
    for s in lib.symbols() {
        let [_, _, w, h] = s.atlas_rect;
        if w > 0 && h > 0 {
            assert!((s.size_mm[0] - f32::from(w) * PX_MM).abs() < 1e-4, "{s:?}");
            assert!((s.size_mm[1] - f32::from(h) * PX_MM).abs() < 1e-4, "{s:?}");
        }
    }
    // The flare: 22 px, so 5.82 mm (its vector is only 2.85 mm wide).
    assert!((lib.symbol("LIGHTS11").unwrap().size_mm[0] - 22.0 * PX_MM).abs() < 1e-4);
}

/// Atlas pixels of a symbol with some colour, as offsets from its pivot.
fn inked(lib: &Library, name: &str) -> Vec<(i32, i32)> {
    let atlas = image::load_from_memory(lib.atlas_png(ColourMode::Day))
        .unwrap()
        .to_rgba8();
    let s = lib.symbol(name).unwrap();
    let [x, y, w, h] = s.atlas_rect.map(u32::from);
    let mut out = Vec::new();
    for dy in 0..h {
        for dx in 0..w {
            if atlas.get_pixel(x + dx, y + dy)[3] > 0 {
                out.push((
                    dx as i32 - i32::from(s.pivot[0]),
                    dy as i32 - i32::from(s.pivot[1]),
                ));
            }
        }
    }
    out
}

#[test]
fn flare_bitmaps_are_pre_rotated() {
    let lib = Library::builtin();
    // The flares' vectors point up; their bitmaps are drawn already turned.
    // LIGHTS11/12/13 point to 135 degrees: every coloured pixel lies right
    // of and below the pivot. LIGHTDEF points to 45: right of and above.
    for (name, want_deg, quadrant) in [
        ("LIGHTS11", 135.0, (1, 1)),
        ("LIGHTS12", 135.0, (1, 1)),
        ("LIGHTS13", 135.0, (1, 1)),
        ("LIGHTDEF", 45.0, (1, -1)),
    ] {
        let ink = inked(lib, name);
        assert!(ink.len() > 20, "{name}: {} pixels", ink.len());
        assert!(
            ink.iter()
                .all(|&(dx, dy)| dx * quadrant.0 >= 0 && dy * quadrant.1 >= 0),
            "{name}: {ink:?}"
        );
        // Mean direction of the ink from the pivot, clockwise from up.
        let (sx, sy) = ink.iter().fold((0.0f64, 0.0f64), |(a, b), &(dx, dy)| {
            (a + f64::from(dx), b + f64::from(dy))
        });
        let deg = sx.atan2(-sy).to_degrees().rem_euclid(360.0);
        assert!((deg - want_deg).abs() < 10.0, "{name}: ink points to {deg}");
        let got = lib.symbol(name).unwrap().bitmap_angle_deg;
        assert_eq!(f64::from(got), want_deg, "{name}");
    }
    // Every other bitmap is drawn upright, as its vector is.
    for s in lib.symbols() {
        let pre = ["LIGHTS11", "LIGHTS12", "LIGHTS13", "LIGHTDEF"]
            .iter()
            .any(|n| lib.symbol(n).unwrap().id == s.id);
        if !pre {
            assert_eq!(s.bitmap_angle_deg, 0.0, "{s:?}");
        }
    }
}

#[test]
fn line_styles_and_patterns() {
    let lib = Library::builtin();
    let ls = lib.line_style("ACHARE51").expect("ACHARE51 line style");
    assert!((ls.size_mm[0] - 30.30).abs() < 1e-4 && (ls.size_mm[1] - 5.03).abs() < 1e-4);
    assert!(ls.hpgl.starts_with("SPA;SW1;"));
    assert_eq!(ls.colour_ref, "ACHMGD");
    let p = lib.pattern("DIAMOND1").expect("DIAMOND1 pattern");
    assert!(p.atlas_rect.is_none());
    assert_eq!(p.colour_ref, "\\DEPCN");
    let f = lib.pattern("FSHFAC04").expect("FSHFAC04 pattern");
    assert_eq!(f.atlas_rect, Some([257, 1007, 40, 40]));
    assert!(f.staggered);
    assert!(lib.line_style("NOSUCH").is_none());
}

#[test]
fn atlas_png_decodes() {
    let lib = Library::builtin();
    for mode in MODES {
        let img = image::load_from_memory_with_format(lib.atlas_png(mode), image::ImageFormat::Png)
            .expect("atlas decodes");
        let (w, h) = (img.width(), img.height());
        // The XML gives no atlas size; every bitmap it places must fit.
        let rects = lib
            .symbols()
            .iter()
            .map(|s| s.atlas_rect)
            .chain(lib.patterns().iter().filter_map(|p| p.atlas_rect));
        for [x, y, rw, rh] in rects {
            assert!(
                u32::from(x) + u32::from(rw) <= w && u32::from(y) + u32::from(rh) <= h,
                "{mode:?}: rect {x},{y},{rw},{rh} outside {w}x{h}"
            );
        }
    }
    assert_ne!(
        lib.atlas_png(ColourMode::Day).as_ptr(),
        lib.atlas_png(ColourMode::Night).as_ptr()
    );
}

#[test]
fn bad_xml_is_an_error() {
    assert!(Library::from_xml(b"<chartsymbols><color-tables>").is_err());
    assert!(Library::from_xml(b"not xml at all <<<").is_err());
    assert!(Library::from_xml(b"<chartsymbols></chartsymbols>").is_err());
}

// ---------------------------------------------------------------------------
// HPGL drawings and bitmap patterns.

use dhruva_s52::parse_colour_ref;

const BITMAP_PATTERNS: [&str; 8] = [
    "FOULAR01", "FOULAR02", "CROSSX01", "CROSSX02", "NODATA04", "FSHFAC04", "FSHHAV02", "MARSHES1",
];

#[test]
fn every_line_style_has_a_drawing() {
    let lib = Library::builtin();
    assert_eq!(lib.line_style_count(), 57);
    for l in lib.line_styles() {
        let name = &l.name;
        // PLNRTE03 is one filled circle (`PM0;CI86;PM2;FP`) and no stroke.
        assert!(
            !l.drawing.strokes.is_empty() || !l.drawing.fills.is_empty(),
            "{name} has no stroke or fill"
        );
        if name != "PLNRTE03" {
            assert!(!l.drawing.strokes.is_empty(), "{name} has no stroke");
        }
        assert!(!l.colours.is_empty(), "{name} has no colours");
        for s in &l.drawing.strokes {
            assert!(s.colour < l.colours.len(), "{name} colour index");
        }
    }
}

#[test]
fn every_vector_pattern_has_a_drawing() {
    let lib = Library::builtin();
    let mut vector = 0;
    for p in lib.patterns() {
        if p.raster_symbol.is_some() {
            continue;
        }
        vector += 1;
        assert!(
            !p.drawing.strokes.is_empty() || !p.drawing.fills.is_empty(),
            "{} has no drawing",
            p.name
        );
        assert!(p.cell_mm[0] > 0.0 && p.cell_mm[1] > 0.0, "{}", p.name);
    }
    assert!(vector > 20, "{vector}");
}

#[test]
fn achare51_repeat_is_32_28_mm() {
    let l = Library::builtin().line_style("ACHARE51").expect("ACHARE51");
    assert!((l.repeat_mm - 32.28).abs() < 0.005, "{}", l.repeat_mm);
}

#[test]
fn airare02_cell_is_38_24_mm_wide() {
    let p = Library::builtin().pattern("AIRARE02").expect("AIRARE02");
    assert!((p.cell_mm[0] - 38.24).abs() < 0.005, "{:?}", p.cell_mm);
    assert_eq!(p.box_min_units[0], 435);
}

#[test]
fn bitmap_patterns_have_symbols() {
    let lib = Library::builtin();
    for name in BITMAP_PATTERNS {
        let p = lib.pattern(name).expect(name);
        let id = p
            .raster_symbol
            .unwrap_or_else(|| panic!("{name} no symbol"));
        let sym = &lib.symbols()[usize::from(id)];
        assert_eq!(sym.id, id, "{name}");
        assert_eq!(Some(sym.atlas_rect), p.atlas_rect, "{name}");
        assert!(!sym.rotates && sym.bitmap_angle_deg == 0.0, "{name}");
        assert!(lib.symbol(name).is_none(), "{name} must not be named");
    }
    let n = lib
        .patterns()
        .iter()
        .filter(|p| p.raster_symbol.is_some())
        .count();
    assert_eq!(n, 8);
}

#[test]
fn multi_colour_ref_parses() {
    let lib = Library::builtin();
    if let Some(l) = lib.line_styles().find(|l| l.colours.len() > 1) {
        assert_eq!(l.colours.len(), parse_colour_ref(&l.colour_ref).len());
    }
    let r = parse_colour_ref("ACHMGDBCHBLK");
    assert_eq!(r.len(), 2);
    assert_eq!(r[1], ('B', "CHBLK".to_string()));
}

#[test]
fn bitmap_pattern_cell_is_bitmap_size() {
    // A pattern drawn from a bitmap steps by the bitmap alone (OpenCPN
    // chartsymbols.cpp:572-578, s52plib.cpp:10224-10225). MARSHES1 is
    // 40 x 40 px and FOULAR01 32 x 32 px (chartsymbols.xml).
    let lib = Library::builtin();
    let px = 25.4_f32 / 96.0;
    for (name, side) in [("MARSHES1", 40.0), ("FOULAR01", 32.0)] {
        let p = lib.pattern(name).expect(name);
        assert!(
            (p.cell_mm[0] - side * px).abs() < 1e-4,
            "{name} {:?}",
            p.cell_mm
        );
        assert!(
            (p.cell_mm[1] - side * px).abs() < 1e-4,
            "{name} {:?}",
            p.cell_mm
        );
        assert_eq!(p.box_min_units, [0, 0], "{name}");
    }
    for name in BITMAP_PATTERNS {
        let p = lib.pattern(name).expect(name);
        let r = p.atlas_rect.expect(name);
        assert!((p.cell_mm[0] - f32::from(r[2]) * px).abs() < 1e-4, "{name}");
        assert!((p.cell_mm[1] - f32::from(r[3]) * px).abs() < 1e-4, "{name}");
    }
}

// ---------------------------------------------------------------------------
// Brightened marks at Dusk and Night (docs: vector chart drawing design,
// "Night colours").

fn lum([r, g, b]: [u8; 3]) -> f64 {
    let f = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn rgb(c: [u8; 4]) -> [u8; 3] {
    [c[0], c[1], c[2]]
}

const WATERS: [&str; 4] = ["DEPDW", "DEPMD", "DEPMS", "DEPVS"];
const DARK_MODES: [ColourMode; 2] = [ColourMode::Dusk, ColourMode::Night];

/// Dhruva's own Night area colours, in place of the S-52 ones.
const NIGHT_AREAS: [(&str, [u8; 3]); 9] = [
    ("NODTA", [35, 36, 38]),
    ("DEPDW", [4, 5, 7]),
    ("DEPMD", [7, 16, 26]),
    ("DEPMS", [10, 27, 47]),
    ("DEPVS", [14, 38, 68]),
    ("DEPIT", [18, 38, 28]),
    ("LANDA", [38, 29, 17]),
    ("CHBRN", [47, 36, 18]),
    ("LANDF", [88, 68, 32]),
];

/// What marks must stand out from: the water, and at Night, where Dhruva's
/// areas are lighter than the S-52 ones, drying areas and land too.
fn grounds(mode: ColourMode) -> &'static [&'static str] {
    match mode {
        ColourMode::Night => &[
            "DEPDW", "DEPMD", "DEPMS", "DEPVS", "DEPIT", "LANDA", "NODTA",
        ],
        _ => &WATERS,
    }
}
const LIFTED: [&str; 22] = [
    "CHRED", "CHGRN", "CHYLW", "LITRD", "LITGN", "LITYW", "ISDNG", "DNGHL", "CHBLK", "CHGRD",
    "CHGRF", "CSTLN", "SNDG1", "SNDG2", "DEPSC", "DEPCN", "CHMGD", "CHMGF", "TRFCD", "TRFCF",
    "CHCOR", "NINFO",
];

#[test]
fn marks_stand_out_from_water() {
    let lib = Library::builtin();
    for mode in DARK_MODES {
        for token in [
            "CHRED", "CHGRN", "CHYLW", "LITRD", "LITGN", "LITYW", "ISDNG", "DNGHL", "CHBLK",
            "SNDG2",
        ] {
            for &water in grounds(mode) {
                let c = contrast(rgb(lib.colour(token, mode)), rgb(lib.colour(water, mode)));
                println!("CONTRAST {mode:?} {token} vs {water}: {c:.2}");
                assert!(c >= 3.0, "{mode:?} {token} on {water}: {c:.2}");
            }
        }
    }
}

#[test]
fn area_tokens_and_day_are_unchanged() {
    let lib = Library::builtin();
    let xml = std::str::from_utf8(include_bytes!("../data/chartsymbols.xml")).unwrap();
    for (table, mode) in [
        ("DAY_BRIGHT", ColourMode::Day),
        ("DUSK", ColourMode::Dusk),
        ("NIGHT", ColourMode::Night),
    ] {
        let start = xml.find(&format!("<color-table name=\"{table}\"")).unwrap();
        let end = xml[start..].find("</color-table>").unwrap() + start;
        for line in xml[start..end].lines().filter(|l| l.contains("<color ")) {
            let attr = |k: &str| {
                let i = line.find(&format!("{k}=\"")).unwrap() + k.len() + 2;
                line[i..].split('"').next().unwrap().to_string()
            };
            let name = attr("name");
            let src: [u8; 3] = [
                attr("r").parse().unwrap(),
                attr("g").parse().unwrap(),
                attr("b").parse().unwrap(),
            ];
            let got = rgb(lib.colour(&name, mode));
            let own_night =
                mode == ColourMode::Night && NIGHT_AREAS.iter().any(|(t, _)| *t == name);
            if mode == ColourMode::Day || (!LIFTED.contains(&name.as_str()) && !own_night) {
                let want = if mode == ColourMode::Night && src.iter().all(|&c| c >= 180) {
                    let m = f32::from(*src.iter().max().unwrap());
                    src.map(|c| (f32::from(c) * 120.0 / m).round() as u8)
                } else {
                    src
                };
                assert_eq!(got, want, "{name} {mode:?}");
            }
        }
    }
}

#[test]
fn night_areas_are_dhruvas_own() {
    let lib = Library::builtin();
    for (token, want) in NIGHT_AREAS {
        assert_eq!(rgb(lib.colour(token, ColourMode::Night)), want, "{token}");
    }
}

/// CIE L*a*b* (D65) of an sRGB colour.
fn lab([r, g, b]: [u8; 3]) -> [f64; 3] {
    let lin = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

#[test]
fn night_areas_can_be_told_apart() {
    let lib = Library::builtin();
    let areas = [
        "DEPDW", "DEPMD", "DEPMS", "DEPVS", "DEPIT", "LANDA", "NODTA",
    ];
    let of = |t| rgb(lib.colour(t, ColourMode::Night));
    // CIE76: the distance in Lab.
    let dist = |a: [u8; 3], b: [u8; 3]| {
        lab(a)
            .iter()
            .zip(lab(b))
            .map(|(x, y)| (x - y).powi(2))
            .sum::<f64>()
            .sqrt()
    };
    for (i, a) in areas.iter().enumerate() {
        for b in &areas[i + 1..] {
            let d = dist(of(a), of(b));
            assert!(d >= 7.0, "{a} and {b}: {d:.1}");
        }
    }
    // Unknown depth must not look like any depth or like land. The Night
    // wind wash lays red over both colours at 21 % opacity.
    let wash = |c: [u8; 3], red: u8| {
        let over = |c: u8, w: u8| (f64::from(c) * 0.79 + f64::from(w) * 0.21).round() as u8;
        [over(c[0], red), over(c[1], 0), over(c[2], 0)]
    };
    let (mut least, mut least_washed) = (f64::MAX, f64::MAX);
    for other in areas.iter().filter(|&&a| a != "NODTA") {
        let d = dist(of("NODTA"), of(other));
        assert!(d >= 10.0, "NODTA and {other}: {d:.1}");
        least = least.min(d);
        for red in [40, 75, 110, 150, 185, 220, 255] {
            let d = dist(wash(of("NODTA"), red), wash(of(other), red));
            assert!(d >= 7.0, "NODTA and {other} under red {red}: {d:.1}");
            least_washed = least_washed.min(d);
        }
    }
    println!("NODTA least distance {least:.2}, washed {least_washed:.2}");
    // The water gets lighter from deep to shallow.
    for pair in WATERS.windows(2) {
        assert!(lum(of(pair[0])) < lum(of(pair[1])), "{pair:?}");
    }
}

#[test]
fn dusk_marks_are_unchanged() {
    let lib = Library::builtin();
    let want: [(&str, [u8; 3]); 22] = [
        ("CHRED", [192, 67, 84]),
        ("CHGRN", [77, 167, 64]),
        ("CHYLW", [146, 131, 43]),
        ("LITRD", [192, 67, 84]),
        ("LITGN", [77, 167, 64]),
        ("LITYW", [146, 131, 43]),
        ("ISDNG", [141, 110, 154]),
        ("DNGHL", [192, 67, 84]),
        ("CHBLK", [123, 137, 139]),
        ("CHGRD", [92, 103, 104]),
        ("CHGRF", [62, 70, 70]),
        ("CSTLN", [103, 114, 116]),
        ("SNDG1", [78, 87, 87]),
        ("SNDG2", [135, 148, 150]),
        ("DEPSC", [103, 114, 116]),
        ("DEPCN", [55, 61, 61]),
        ("CHMGD", [98, 77, 108]),
        ("CHMGF", [66, 23, 65]),
        ("TRFCD", [84, 66, 92]),
        ("TRFCF", [66, 23, 65]),
        ("CHCOR", [135, 68, 34]),
        ("NINFO", [135, 68, 34]),
    ];
    for (token, want) in want {
        assert_eq!(rgb(lib.colour(token, ColourMode::Dusk)), want, "{token}");
    }
    // The Dusk symbol atlas, as a hash (FNV-1a) of its pixels.
    let img = image::load_from_memory(lib.atlas_png(ColourMode::Dusk))
        .unwrap()
        .to_rgba8();
    let hash = img
        .as_raw()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    assert_eq!(hash, 0x91fb_f6db_a51a_1871);
}

/// Area boundaries and the depth contours are no brighter than before the
/// Night marks were raised for the lighter Night areas.
#[test]
fn night_boundaries_stay_as_bright() {
    let lib = Library::builtin();
    for (token, want) in [
        ("CHMGD", [116u8, 40, 116]),
        ("CHMGF", [100, 35, 100]),
        ("TRFCD", [111, 38, 111]),
        ("TRFCF", [100, 35, 100]),
        ("DEPCN", [59, 64, 66]),
    ] {
        let got = rgb(lib.colour(token, ColourMode::Night));
        assert!(
            got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1),
            "{token}: {got:?}, was {want:?}"
        );
    }
}

#[test]
fn day_atlas_is_embedded_file() {
    let lib = Library::builtin();
    assert_eq!(
        lib.atlas_png(ColourMode::Day),
        &include_bytes!("../data/rastersymbols-day.png")[..]
    );
}

#[test]
fn lifted_atlas_keeps_size_and_alpha() {
    let lib = Library::builtin();
    for (mode, src) in [
        (
            ColourMode::Dusk,
            &include_bytes!("../data/rastersymbols-dusk.png")[..],
        ),
        (
            ColourMode::Night,
            &include_bytes!("../data/rastersymbols-dark.png")[..],
        ),
    ] {
        let a = image::load_from_memory(src).unwrap().to_rgba8();
        let b = image::load_from_memory(lib.atlas_png(mode))
            .unwrap()
            .to_rgba8();
        assert_eq!(a.dimensions(), b.dimensions());
        for (p, q) in a.pixels().zip(b.pixels()) {
            assert_eq!(p[3], q[3], "{mode:?}");
        }
        // Same slice every call.
        assert_eq!(lib.atlas_png(mode).as_ptr(), lib.atlas_png(mode).as_ptr());
    }
}

#[test]
fn night_has_no_white_anywhere() {
    let lib = Library::builtin();
    for token in lib.colour_tokens() {
        let [r, g, b] = rgb(lib.colour(token, ColourMode::Night));
        assert!(r < 180 || g < 180 || b < 180, "{token}: {r},{g},{b}");
        if r.max(g).max(b) - r.min(g).min(b) < 20 {
            assert!(r.max(g).max(b) <= 120, "grey {token}: {r},{g},{b}");
        }
    }
    let img = image::load_from_memory(lib.atlas_png(ColourMode::Night))
        .unwrap()
        .to_rgba8();
    for p in img.pixels().filter(|p| p[3] > 0) {
        assert!(p[0] < 180 || p[1] < 180 || p[2] < 180, "white pixel {p:?}");
        // Greys: slack for premultiplied rounding at low alpha.
        let limit = 120 + (128 / u32::from(p[3])) as u8 + 1;
        if p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]) < 20 {
            assert!(p[0].max(p[1]).max(p[2]) <= limit, "bright grey {p:?}");
        }
    }
}

#[test]
fn boundaries_quieter_than_dangers_and_contour_brighter() {
    let lib = Library::builtin();
    let n = ColourMode::Night;
    let d = rgb(lib.colour("DEPDW", n));
    let isdng = contrast(rgb(lib.colour("ISDNG", n)), d);
    for t in ["CHMGF", "TRFCF"] {
        let c = contrast(rgb(lib.colour(t, n)), d);
        assert!(c < isdng, "{t} {c:.2} vs ISDNG {isdng:.2}");
    }
    let l = |t| lum(rgb(lib.colour(t, n)));
    assert!(l("DEPSC") > l("DEPCN"));
}

/// The most common opaque colour of a symbol that is not near black (the
/// outline), found in the source atlas, read at the same pixels of the
/// lifted atlas.
fn fill_colour(lib: &Library, mode: ColourMode, name: &str) -> [u8; 3] {
    let src = match mode {
        ColourMode::Dusk => &include_bytes!("../data/rastersymbols-dusk.png")[..],
        _ => &include_bytes!("../data/rastersymbols-dark.png")[..],
    };
    let a = image::load_from_memory(src).unwrap().to_rgba8();
    let b = image::load_from_memory(lib.atlas_png(mode))
        .unwrap()
        .to_rgba8();
    let [x, y, w, h] = lib.symbol(name).unwrap().atlas_rect.map(u32::from);
    let mut counts: std::collections::HashMap<[u8; 3], usize> = Default::default();
    for dy in 0..h {
        for dx in 0..w {
            let p = a.get_pixel(x + dx, y + dy);
            if p[3] == 255 && p[0].max(p[1]).max(p[2]) > 12 {
                let q = b.get_pixel(x + dx, y + dy);
                *counts.entry([q[0], q[1], q[2]]).or_default() += 1;
            }
        }
    }
    counts
        .into_iter()
        .max_by_key(|&(c, n)| (n, c))
        .unwrap_or_else(|| panic!("{name} has no fill"))
        .0
}

#[test]
fn symbol_fills_stand_out_from_water() {
    let lib = Library::builtin();
    for mode in DARK_MODES {
        for name in [
            "BOYLAT13", "BOYLAT14", "BOYSPP11", "WRECKS05", "ISODGR01", "LIGHTS11", "LIGHTS12",
            "LIGHTS13",
        ] {
            let fill = fill_colour(lib, mode, name);
            for &water in grounds(mode) {
                let c = contrast(fill, rgb(lib.colour(water, mode)));
                println!("CONTRAST {mode:?} symbol {name} {fill:?} vs {water}: {c:.2}");
                assert!(c >= 3.0, "{mode:?} {name} {fill:?} on {water}: {c:.2}");
            }
        }
    }
}

#[test]
fn shallow_colour_ids_are_the_water_shallower_than_the_safety_depth() {
    let lib = dhruva_s52::Library::builtin();
    let tokens: Vec<&str> = lib
        .shallow_colour_ids()
        .into_iter()
        .map(|i| lib.colour_tokens()[usize::from(i)].as_str())
        .collect();
    assert_eq!(tokens, ["DEPIT", "DEPVS", "DEPMS"]);
}
