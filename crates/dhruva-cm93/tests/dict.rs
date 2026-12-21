// SPDX-License-Identifier: GPL-3.0-or-later

use dhruva_cm93::{AttrType, Cm93Error, Dictionary};
use std::fs;
use std::path::Path;

fn test_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict")
}

fn copy_dict(to: &Path) {
    for f in ["CM93OBJ.DIC", "CM93ATTR.DIC"] {
        fs::copy(test_dir().join(f), to.join(f)).unwrap();
    }
}

#[test]
fn loads_test_dictionary() {
    let d = Dictionary::load(&test_dir()).unwrap();
    assert_eq!(d.class(1), Some("M_COVR"));
    assert_eq!(d.class(2), Some("_m_sor"));
    assert_eq!(d.class(8), Some("$AREAS"));
    assert_eq!(d.class(10), Some("SOUNDG"));
    assert_eq!(d.class(0), None);
    assert_eq!(d.class(999), None);
    assert_eq!(d.attr(1), Some(("OBJNAM", AttrType::String)));
    assert_eq!(d.attr(3), Some(("COLMAR", AttrType::List)));
    assert_eq!(d.attr(8), Some(("_wgsox", AttrType::Float)));
    assert_eq!(d.attr(10), Some(("DRVAL1", AttrType::Word)));
    assert_eq!(d.attr(12), Some(("CATCOV", AttrType::Byte)));
    assert_eq!(d.attr(13), Some(("BIGNUM", AttrType::Long)));
    assert_eq!(d.attr(14), Some(("CMPLX1", AttrType::Complex)));
    // Unknown type names carry no type, as in OpenCPN.
    assert_eq!(d.attr(15), None);
    assert_eq!(d.attr(0), None);
    assert_eq!(d.attr(500), None);
}

#[test]
fn finds_dictionary_above_root() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a");
    let c = a.join("b").join("c");
    fs::create_dir_all(&c).unwrap();
    copy_dict(&a);
    assert_eq!(Dictionary::find(&c, &a), Some(a.clone()));
    assert_eq!(Dictionary::find(&a, &a), Some(a));
}

#[test]
fn find_stops_at_chart_folder() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a");
    let c = a.join("b").join("c");
    fs::create_dir_all(&c).unwrap();
    copy_dict(&a);
    assert_eq!(Dictionary::find(&c, &a.join("b")), None);
}

#[test]
fn find_ignores_start_outside_stop() {
    let t = tempfile::tempdir().unwrap();
    copy_dict(t.path());
    let other = t.path().join("x");
    fs::create_dir_all(&other).unwrap();
    let stop = t.path().join("y");
    fs::create_dir_all(&stop).unwrap();
    assert_eq!(Dictionary::find(&other, &stop), None);
}

#[test]
fn lower_case_names_load() {
    let t = tempfile::tempdir().unwrap();
    fs::copy(test_dir().join("CM93OBJ.DIC"), t.path().join("cm93obj.dic")).unwrap();
    fs::copy(
        test_dir().join("CM93ATTR.DIC"),
        t.path().join("cm93attr.dic"),
    )
    .unwrap();
    let d = Dictionary::load(t.path()).unwrap();
    assert_eq!(d.class(5), Some("LIGHTS"));
    assert_eq!(d.attr(5), Some(("CATLIT", AttrType::List)));
}

#[test]
fn attrlut_is_used_when_present_and_wins() {
    // OpenCPN reads ATTRLUT.DIC first and only falls back to CM93ATTR.DIC.
    let t = tempfile::tempdir().unwrap();
    copy_dict(t.path());
    fs::write(
        t.path().join("ATTRLUT.DIC"),
        "; made up\r\nOBJNAM|1|x|y|z|aSTRING\r\nVALSOU|2|x|y|z|aFLOAT\r\n",
    )
    .unwrap();
    let d = Dictionary::load(t.path()).unwrap();
    assert_eq!(d.attr(2), Some(("VALSOU", AttrType::Float)));
    assert_eq!(d.attr(3), None);
    // ATTRLUT.DIC alone is enough with the object file.
    fs::remove_file(t.path().join("CM93ATTR.DIC")).unwrap();
    assert!(Dictionary::load(t.path()).is_ok());
}

#[test]
fn missing_files_are_errors() {
    let t = tempfile::tempdir().unwrap();
    assert!(Dictionary::load(t.path()).is_err());
    fs::copy(test_dir().join("CM93OBJ.DIC"), t.path().join("CM93OBJ.DIC")).unwrap();
    assert!(Dictionary::load(t.path()).is_err(), "no attribute file");
}

#[test]
fn malformed_lines_are_skipped() {
    let t = tempfile::tempdir().unwrap();
    fs::write(
        t.path().join("CM93OBJ.DIC"),
        "GOOD01|3|A|6|x\r\nnonsense\r\nBAD|notanumber|A\r\n|4|A\r\nHUGE|99999999|A\r\n",
    )
    .unwrap();
    fs::write(
        t.path().join("CM93ATTR.DIC"),
        "ONE|1|aBYTE\r\nTWO|x|aBYTE\r\n",
    )
    .unwrap();
    let d = Dictionary::load(t.path()).unwrap();
    assert_eq!(d.class(3), Some("GOOD01"));
    assert_eq!(d.class(4), None);
    assert_eq!(d.attr(1), Some(("ONE", AttrType::Byte)));
}

#[test]
fn garbage_file_is_corrupt_not_panic() {
    let t = tempfile::tempdir().unwrap();
    copy_dict(t.path());
    // Deterministic pseudo-random bytes with no '|' in them.
    let mut x = 0x1234_5678u32;
    let junk: Vec<u8> = (0..4096)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let b = (x >> 24) as u8;
            if b == b'|' { 0xFF } else { b }
        })
        .collect();
    fs::write(t.path().join("CM93OBJ.DIC"), &junk).unwrap();
    assert!(matches!(
        Dictionary::load(t.path()),
        Err(Cm93Error::Corrupt(_))
    ));
    // The same bytes with bars still must not panic.
    let barred: Vec<u8> = junk
        .iter()
        .enumerate()
        .map(|(i, b)| if i % 7 == 0 { b'|' } else { *b })
        .collect();
    fs::write(t.path().join("CM93OBJ.DIC"), &barred).unwrap();
    let _ = Dictionary::load(t.path());
    fs::write(t.path().join("CM93OBJ.DIC"), b"").unwrap();
    assert!(Dictionary::load(t.path()).is_err());
}

#[test]
fn oversize_file_is_too_big() {
    let t = tempfile::tempdir().unwrap();
    copy_dict(t.path());
    fs::write(t.path().join("CM93ATTR.DIC"), vec![b'a'; 5 << 20]).unwrap();
    assert!(matches!(
        Dictionary::load(t.path()),
        Err(Cm93Error::TooBig(_))
    ));
}

#[test]
fn find_refuses_parent_dir_components() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a");
    let b = a.join("b");
    fs::create_dir_all(&b).unwrap();
    // A dictionary above the chart folder `a`.
    copy_dict(t.path());
    // `a/..` starts_with `a`, but would climb out of it.
    assert_eq!(Dictionary::find(&a.join(".."), &a), None);
    assert_eq!(Dictionary::find(&b.join("..").join(".."), &a), None);
    assert_eq!(Dictionary::find(&a, &a.join("..")), None);
    assert_eq!(
        Dictionary::find(&a.join("..").join(".."), &a.join("..")),
        None
    );
}
