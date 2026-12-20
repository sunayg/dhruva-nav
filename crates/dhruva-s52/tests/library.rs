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
    assert_eq!(lib.colour_tokens().len(), 63);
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
    // ACHARE02: bitmap 13x16 at (10,10), pivot (6,8); vector 402x503.
    let s = lib.symbol("ACHARE02").expect("ACHARE02");
    assert_eq!(s.atlas_rect, [10, 10, 13, 16]);
    assert_eq!(s.pivot, [6, 8]);
    assert!((s.size_mm[0] - 4.02).abs() < 1e-4 && (s.size_mm[1] - 5.03).abs() < 1e-4);
    // BCNGEN01 is defined twice; the later definition wins (as in OpenCPN):
    // bitmap 10x18 at (147,415), pivot (4,15), no vector -> 0.32 mm/px.
    let b = lib.symbol("BCNGEN01").expect("BCNGEN01");
    assert_eq!(b.atlas_rect, [147, 415, 10, 18]);
    assert_eq!(b.pivot, [4, 15]);
    assert!((b.size_mm[0] - 3.2).abs() < 1e-4 && (b.size_mm[1] - 5.76).abs() < 1e-4);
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
