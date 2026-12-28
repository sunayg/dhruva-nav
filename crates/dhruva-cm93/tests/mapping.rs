// SPDX-License-Identifier: GPL-3.0-or-later

//! Attribute decoding and the CM93 to S-57 mapping.

#[path = "support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::CellWriter;
use dhruva_cm93::{
    Cm93Error, Dictionary, Level, ReadContext, attributes, coverage_date, map_feature, read_cell,
};
use dhruva_s57::S57Cell;
use std::collections::BTreeMap;
use std::path::Path;

// Attribute numbers of the made-up dictionary.
const OBJNAM: u8 = 1;
const INFORM: u8 = 2;
const COLMAR_LIST: u8 = 3;
const RECDAT: u8 = 6;
const SCODE: u8 = 7;
const WGSOX: u8 = 8;
const DRVAL1: u8 = 10;
const CATCOV: u8 = 12;
const BIGNUM: u8 = 13;
const CMPLX1: u8 = 14;
const UNUSED: u8 = 15;
const COLMAR: u8 = 16;
const QUASOU: u8 = 17;
const CATLIT: u8 = 18;
const DGDAT: u8 = 19;

fn dict() -> Dictionary {
    Dictionary::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict")).unwrap()
}

fn s(id: u8, text: &str) -> Vec<u8> {
    let mut v = vec![id];
    v.extend(text.bytes());
    v.push(0);
    v
}

fn attrs_of(n: u8, block: &[u8]) -> BTreeMap<String, String> {
    attributes(n, block, &dict()).unwrap()
}

fn get<'a>(m: &'a BTreeMap<String, String>, k: &str) -> Option<&'a str> {
    m.get(k).map(String::as_str)
}

fn map(class: &str, kind: u8, pairs: &[(&str, &str)]) -> (String, BTreeMap<String, String>) {
    let mut a: BTreeMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let c = map_feature(class, kind, &mut a);
    (c, a)
}

#[test]
fn every_attribute_type_decodes() {
    let mut b = s(OBJNAM, "Light");
    b.extend([DRVAL1, 0x7d, 0x00]); // word 125 -> 12.5
    b.extend([CATCOV, 2]);
    b.push(BIGNUM);
    b.extend((-5i32).to_le_bytes());
    b.push(WGSOX);
    b.extend(1.5f32.to_le_bytes());
    b.extend([CMPLX1, 9, 9, 9, b'o', b'k', 0]); // 3 skipped, then a string
    b.extend([COLMAR_LIST, 3, 1, 2, 3]); // a list
    let a = attrs_of(7, &b);
    assert_eq!(get(&a, "OBJNAM"), Some("Light"));
    assert_eq!(get(&a, "DRVAL1"), Some("12.5"));
    assert_eq!(get(&a, "CATCOV"), Some("2"));
    assert_eq!(get(&a, "BIGNUM"), Some("-5"));
    assert_eq!(get(&a, "_wgsox"), Some("1.5"));
    assert_eq!(get(&a, "CMPLX1"), Some("ok"));
    // A list value is kept as it is; the key is the S-57 name.
    assert_eq!(get(&a, "COLOUR"), Some("1,2,3"));
    assert_eq!(a.len(), 7);
}

#[test]
fn empty_list_and_empty_string() {
    let mut b = vec![COLMAR_LIST, 0];
    b.extend(s(OBJNAM, ""));
    let a = attrs_of(2, &b);
    assert_eq!(get(&a, "COLOUR"), Some(""));
    assert_eq!(get(&a, "OBJNAM"), Some(""));
}

#[test]
fn unknown_type_ends_list_keeps_rest() {
    // A type-less attribute (15) ends the list; so does a number that is
    // not in the dictionary. What came before is kept.
    for stop in [UNUSED, 200] {
        let mut b = s(OBJNAM, "a");
        b.extend([CATCOV, 1]);
        b.push(stop);
        b.extend(s(INFORM, "never"));
        let a = attrs_of(3, &b);
        assert_eq!(a.len(), 2, "stop {stop}");
        assert_eq!(get(&a, "OBJNAM"), Some("a"));
        assert_eq!(get(&a, "CATCOV"), Some("1"));
    }
}

#[test]
fn short_byte_count_is_corrupt() {
    let cases: Vec<(&str, u8, Vec<u8>)> = vec![
        ("byte", 1, vec![CATCOV]),
        ("word", 1, vec![DRVAL1, 1]),
        ("long", 1, vec![BIGNUM, 1, 2, 3]),
        ("float", 1, vec![WGSOX, 1, 2, 3]),
        ("string not ended", 1, vec![OBJNAM, b'a', b'b']),
        ("complex head", 1, vec![CMPLX1, 1, 2]),
        ("complex not ended", 1, vec![CMPLX1, 1, 2, 3, b'x']),
        ("list longer than block", 1, vec![COLMAR_LIST, 5, 1, 2]),
        ("list without count", 1, vec![COLMAR_LIST]),
    ];
    for (what, n, block) in cases {
        match attributes(n, &block, &dict()) {
            Err(Cm93Error::Corrupt(_)) => {}
            other => panic!("{what}: {other:?}"),
        }
    }
}

#[test]
fn block_that_ends_early_keeps_what_was_read() {
    // The count says 5 but the block ends cleanly after two attributes.
    let mut b = s(OBJNAM, "a");
    b.extend([CATCOV, 1]);
    let a = attrs_of(5, &b);
    assert_eq!(a.len(), 2);
    // And a count of 0 reads nothing, whatever the block holds.
    assert!(attrs_of(0, &b).is_empty());
}

#[test]
fn latin1_string() {
    let a = attrs_of(1, &[OBJNAM, b'C', b'a', b'f', 0xE9, 0]);
    assert_eq!(get(&a, "OBJNAM"), Some("Café"));
}

#[test]
fn class_renames() {
    for (from, to) in [
        ("ITDARE", "DEPARE"),
        ("_m_sor", "M_COVR"),
        ("SPOGRD", "DMPGRD"),
        ("FSHHAV", "FSHFAC"),
        ("OFSPRD", "CTNARE"),
    ] {
        assert_eq!(map(from, 4, &[]).0, to, "{from}");
    }
    // Other classes, including odd ones, are left alone.
    for same in ["DEPARE", "M_COVR", "LNDARE", "BOYLAT", "weird", ""] {
        assert_eq!(map(same, 4, &[]).0, same);
    }
}

#[test]
fn an_intertidal_area_keeps_that_it_dries() {
    // `ITDARE` becomes a depth area, mostly with no depth. That it covers
    // and uncovers is known, and must not be lost with the class.
    let (class, a) = map("ITDARE", 4, &[]);
    assert_eq!(class, "DEPARE");
    assert_eq!(get(&a, "WATLEV"), Some("4"));
    assert_eq!(get(&a, "DRVAL1"), None, "no depth is made up");
    // The class decides, also against a `WATLEV` that says otherwise.
    let (_, a) = map("ITDARE", 4, &[("WATLEV", "3")]);
    assert_eq!(get(&a, "WATLEV"), Some("4"));
    // Any other depth area says nothing of the kind.
    let (_, a) = map("DEPARE", 4, &[]);
    assert_eq!(get(&a, "WATLEV"), None);
}

#[test]
fn colmar_becomes_colour() {
    let table = [
        (1, "4"),
        (2, "2"),
        (3, "3"),
        (4, "6"),
        (5, "1"),
        (6, "11"),
        (7, "2,6"),
        (8, "2,6,2"),
        (9, "6,2"),
        (10, "6,2,6"),
        (11, "3,1"),
        (12, "4,3,4"),
        (13, "3,4,3"),
        (14, "2,3,2"),
        (15, "6,3,6"),
        (16, "4,3"),
        (17, "3,4"),
        (18, "4,1"),
    ];
    for (v, want) in table {
        let a = attrs_of(1, &[COLMAR, v]);
        assert_eq!(get(&a, "COLOUR"), Some(want), "COLMAR {v}");
        assert!(!a.contains_key("COLMAR"));
    }
    // Outside the table the number stays, still under the S-57 name.
    let a = attrs_of(1, &[COLMAR, 42]);
    assert_eq!(get(&a, "COLOUR"), Some("42"));
    let a = attrs_of(1, &[COLMAR, 0]);
    assert_eq!(get(&a, "COLOUR"), Some("0"));
}

#[test]
fn quasou_and_catlit_become_lists() {
    // A single integer is text, which S-57 reads as a one-item list.
    let a = attrs_of(2, &[QUASOU, 3, CATLIT, 12]);
    assert_eq!(get(&a, "QUASOU"), Some("3"));
    assert_eq!(get(&a, "CATLIT"), Some("12"));
    // The list forms keep their items.
    let a = attrs_of(1, &[4, 2, 6, 1]); // QUASOU as aLIST
    assert_eq!(get(&a, "QUASOU"), Some("6,1"));
}

#[test]
fn ii25_becomes_background() {
    let (c, a) = map("$AREAS", 4, &[("$SCODE", "II25")]);
    assert_eq!(c, "$AREAS");
    assert_eq!(get(&a, "$SCODE"), Some("BACKGROUND"));
    let (_, a) = map("$AREAS", 4, &[("$SCODE", "II26")]);
    assert_eq!(get(&a, "$SCODE"), Some("II26"));
    // Only on $AREAS.
    let (_, a) = map("LNDARE", 4, &[("$SCODE", "II25")]);
    assert_eq!(get(&a, "$SCODE"), Some("II25"));
    // Through the decoder too.
    assert_eq!(get(&attrs_of(1, &s(SCODE, "II25")), "$SCODE"), Some("II25"));
}

#[test]
fn inform_names_each_cm93_aid_class() {
    for class in [
        "LITFLT", "LITVES", "LIGHTS", "BCNSPP", "BCNLAT", "BOYSPP", "BOYLAT", "TOWERS", "_slgto",
        "_boygn", "_bcngn", "_extgn",
    ] {
        let (c, a) = map(class, 1, &[("INFORM", "Fl R 4s")]);
        assert_eq!(c, class);
        assert_eq!(get(&a, "OBJNAM"), Some("Fl R 4s"), "{class}");
        assert!(!a.contains_key("INFORM"), "{class}");
    }
    // An existing OBJNAM wins and INFORM stays.
    let (_, a) = map("LIGHTS", 1, &[("INFORM", "i"), ("OBJNAM", "o")]);
    assert_eq!(get(&a, "OBJNAM"), Some("o"));
    assert_eq!(get(&a, "INFORM"), Some("i"));
    // Not an aid class.
    let (c, a) = map("DEPARE", 1, &[("INFORM", "i")]);
    assert_eq!(c, "DEPARE");
    assert_eq!(get(&a, "INFORM"), Some("i"));
    assert!(!a.contains_key("OBJNAM"));
    // Not a point: OpenCPN only does this for point objects.
    let (_, a) = map("LIGHTS", 2, &[("INFORM", "i")]);
    assert!(!a.contains_key("OBJNAM"));
    // The prefix is case-sensitive, as strncmp is.
    let (_, a) = map("lights", 1, &[("INFORM", "i")]);
    assert!(!a.contains_key("OBJNAM"));
}

#[test]
fn coverage_date_rules() {
    let m = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    assert_eq!(
        coverage_date(&m(&[("RECDAT", "20150312")])),
        Some((2015, "20150312".into()))
    );
    assert_eq!(
        coverage_date(&m(&[("_dgdat", "19990101")])),
        Some((1999, "19990101".into()))
    );
    // Not a date: OpenCPN falls back to 20000101.
    for bad in ["", "abc", "2015", "20151301", "20150032", "2015-03-12"] {
        assert_eq!(
            coverage_date(&m(&[("RECDAT", bad)])),
            Some((2000, "20000101".into())),
            "{bad:?}"
        );
    }
    assert_eq!(coverage_date(&m(&[])), None);
    // Longer text is read by its first 8 characters.
    assert_eq!(
        coverage_date(&m(&[("RECDAT", "20150312xx")])),
        Some((2015, "20150312".into()))
    );
}

// ---- through read_cell ----

const E_INDEX: u32 = 2_850_300;
const M_COVR: u8 = 1;
const _M_SOR: u8 = 2;
const ITDARE: u8 = 4;
const LIGHTS: u8 = 5;
const AREAS: u8 = 8;
const LNDARE: u8 = 9;

fn le(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn read_e(w: &CellWriter) -> S57Cell {
    let d = dict();
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: E_INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    read_cell(&w.raw(), &ctx).unwrap().cell
}

fn cell() -> CellWriter {
    CellWriter::new('E', E_INDEX as i32)
}

/// An area with one square ring, with attributes.
fn area(w: &mut CellWriter, class: u8, n: u8, block: &[u8]) {
    let (x0, y0, x1, y1) = (1000u16, 1000u16, 9000u16, 9000u16);
    let a = w.edge(&[(x0, y0), (x0, y1), (x1, y1)]);
    let b = w.edge(&[(x1, y1), (x1, y0), (x0, y0)]);
    w.object_n(class, 4 | 0x80, &le(&[2, a, b]), n, block);
}

#[test]
fn edition_from_recdat() {
    let mut w = cell();
    area(
        &mut w,
        M_COVR,
        2,
        &[&[CATCOV, 1][..], &s(RECDAT, "20150312")].concat(),
    );
    let c = read_e(&w);
    assert_eq!(c.edition, 2015);
    assert_eq!(c.issue_date, "20150312");

    // _dgdat on a CM93-only coverage class (_m_sor) counts the same.
    let mut w = cell();
    area(&mut w, _M_SOR, 1, &s(DGDAT, "20091231"));
    let c = read_e(&w);
    assert_eq!(c.edition, 2009);
    assert_eq!(c.issue_date, "20091231");
    assert_eq!(c.coverage.len(), 1, "_m_sor still marks coverage");
    assert_eq!(c.features[0].class, "M_COVR");

    // Several coverage areas: the newest date.
    let mut w = cell();
    area(&mut w, M_COVR, 1, &s(RECDAT, "20100101"));
    area(&mut w, M_COVR, 1, &s(RECDAT, "20180606"));
    area(&mut w, M_COVR, 1, &s(RECDAT, "20120202"));
    assert_eq!(read_e(&w).edition, 2018);

    // A date that cannot be read is 20000101 (OpenCPN's fallback).
    let mut w = cell();
    area(&mut w, M_COVR, 1, &s(RECDAT, "garbage"));
    let c = read_e(&w);
    assert_eq!((c.edition, c.issue_date.as_str()), (2000, "20000101"));

    // RECDAT on another class is not the cell's edition.
    let mut w = cell();
    area(&mut w, LNDARE, 1, &s(RECDAT, "20150312"));
    let c = read_e(&w);
    assert_eq!((c.edition, c.issue_date.as_str()), (0, ""));
}

#[test]
fn features_carry_mapped_class_and_attributes() {
    let mut w = cell();
    area(
        &mut w,
        ITDARE,
        2,
        &[&s(OBJNAM, "Flats")[..], &[DRVAL1, 50, 0]].concat(),
    );
    area(&mut w, AREAS, 1, &s(SCODE, "II25"));
    let p = w.point2d(500, 500);
    w.object_n(
        LIGHTS,
        1 | 0x80,
        &le(&[p]),
        2,
        &[&s(INFORM, "Fl 5s")[..], &[COLMAR, 3]].concat(),
    );
    area(
        &mut w,
        M_COVR,
        2,
        &[&[WGSOX, 0, 0, 0xa0, 0x40][..], &[CATCOV, 1]].concat(),
    );
    let c = read_e(&w);
    let by = |class: &str| c.features.iter().find(|f| f.class == class).unwrap();
    assert!(c.features.iter().all(|f| f.class != "ITDARE"));
    let d = by("DEPARE");
    assert_eq!(get(&d.attrs, "OBJNAM"), Some("Flats"));
    assert_eq!(get(&d.attrs, "DRVAL1"), Some("5"));
    assert_eq!(get(&by("$AREAS").attrs, "$SCODE"), Some("BACKGROUND"));
    let l = by("LIGHTS");
    assert_eq!(get(&l.attrs, "OBJNAM"), Some("Fl 5s"));
    assert_eq!(get(&l.attrs, "COLOUR"), Some("3"));
    // CM93-only attributes stay for the offset code.
    assert_eq!(get(&by("M_COVR").attrs, "_wgsox"), Some("5"));
}

#[test]
fn bad_attribute_block_is_a_corrupt_cell() {
    let mut w = cell();
    area(&mut w, LNDARE, 1, &[OBJNAM, b'a']); // string never ends
    let d = dict();
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: E_INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    assert!(matches!(
        read_cell(&w.raw(), &ctx),
        Err(Cm93Error::Corrupt(_))
    ));
}

#[test]
fn random_blocks_never_panic() {
    let d = dict();
    let mut x: u64 = 0x1234_5678_9abc_def1;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for _ in 0..20_000 {
        let len = (next() % 40) as usize;
        let block: Vec<u8> = (0..len)
            .map(|_| {
                // Favour real attribute numbers so values are reached.
                let r = next();
                if r % 3 == 0 {
                    (r >> 8) as u8 % 22
                } else {
                    (r >> 16) as u8
                }
            })
            .collect();
        let n = (next() % 12) as u8;
        let _ = attributes(n, &block, &d);
    }
}
