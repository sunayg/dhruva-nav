// SPDX-License-Identifier: GPL-3.0-or-later
//! HARMONIC/IDX reader and format detection, on small invented fixtures.

use std::path::{Path, PathBuf};

use dhruva_tides::{
    DataFile, IdxFile, Place, StationDetail, StationKind, StationRecord, TideError, Units,
    open_data_file,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/idx")
        .join(name)
}

fn open_idx(name: &str) -> (IdxFile, Vec<TideError>) {
    IdxFile::open(&fixture(name)).expect("fixture opens")
}

fn by_name<'a>(f: &'a IdxFile, name: &str) -> &'a StationRecord {
    f.stations()
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("station {name}"))
}

/// Copy a fixture pair into `dir` as `<stem>.IDX` and `<stem>`.
fn copy_pair(dir: &Path, from: &str, stem: &str) -> PathBuf {
    std::fs::copy(fixture(from), dir.join(stem)).unwrap();
    let idx = dir.join(format!("{stem}.IDX"));
    std::fs::copy(fixture(&format!("{from}.IDX")), &idx).unwrap();
    idx
}

fn tables_text() -> String {
    let t = std::fs::read_to_string(fixture("small")).unwrap();
    let end = t.find("# Stations").unwrap();
    t[..end].to_string()
}

/// Write an IDX and HARMONIC pair made of the small tables plus `blocks`.
fn write_pair(dir: &Path, idx: &str, blocks: &str) -> PathBuf {
    std::fs::write(dir.join("t"), format!("{}{blocks}", tables_text())).unwrap();
    let p = dir.join("t.IDX");
    std::fs::write(&p, idx).unwrap();
    p
}

const BLOCK_A: &str = "Alpha\n00:00 :UTC\n1.0 meters\nM2 1.0 0\nS2 1.0 0\nK1 1.0 0\n";

#[test]
fn small_reads() {
    let (f, errs) = open_idx("small.IDX");
    assert!(errs.is_empty(), "{errs:?}");
    let names: Vec<&str> = f.stations().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Testport, Testland",
            "Testport Pier, Testland",
            "Ghost Cove",
            "Little Bay, Testland",
            "Date Line Cay"
        ]
    );
    for (i, s) in f.stations().iter().enumerate() {
        assert_eq!(s.record, i);
    }
    let t = by_name(&f, "Testport, Testland");
    assert_eq!(t.units, Units::Metres);
    assert_eq!(t.kind, StationKind::Tide);
    assert_eq!(t.zone, "America/Montreal");
    assert_eq!(t.pos.lon, -61.5);
    assert_eq!(t.pos.lat, -12.25);
    assert_eq!(t.flood_dir_deg, None);
    assert_eq!(
        t.detail,
        StationDetail::Reference {
            datum_offset: 1.5,
            meridian_s: -18000
        }
    );
    let c = f.constants(0).unwrap();
    assert_eq!(c.amplitude, [1.2, 0.4, 0.25]);
    assert_eq!(c.phase_deg, [100.5, 120.0, 30.25]);

    // `x 0 0` is a zero constituent.
    let lb = by_name(&f, "Little Bay, Testland");
    assert_eq!(lb.zone, "Europe/Paris");
    assert!(matches!(
        lb.detail,
        StationDetail::Reference {
            meridian_s: 3600,
            ..
        }
    ));
    let c = f.constants(lb.record).unwrap();
    assert_eq!(c.amplitude, [0.8, 0.3, 0.0]);
    // Longitude is normalised into -180..180.
    assert_eq!(by_name(&f, "Date Line Cay").pos.lon, -170.0);

    // Subordinate: offsets, reference index, zone from the reference.
    let p = by_name(&f, "Testport Pier, Testland");
    assert_eq!(p.zone, "America/Montreal");
    assert_eq!(p.units, Units::Metres);
    let StationDetail::Subordinate(o) = &p.detail else {
        panic!("subordinate")
    };
    assert_eq!(o.reference, 0);
    assert_eq!(o.high_time_min, -12);
    assert_eq!(o.high_mul, 0.5);
    assert_eq!(o.high_add, 0.1);
    assert_eq!(o.low_time_min, 15);
    assert_eq!(o.low_mul, 1.0, "multiplier 0 means 1");
    assert_eq!(o.low_add, -0.2);
    assert!(matches!(f.constants(1), Err(TideError::InvalidInput(_))));
    assert!(matches!(f.constants(99), Err(TideError::NotFound(_))));

    // Missing reference: kept, reference is usize::MAX.
    let g = by_name(&f, "Ghost Cove");
    let StationDetail::Subordinate(o) = &g.detail else {
        panic!("subordinate")
    };
    assert_eq!(o.reference, usize::MAX);

    let t = f.tables();
    assert_eq!(t.years(), 2026..=2028);
    assert_eq!(t.constituents.len(), 3);
    assert_eq!(t.constituents[0].name, "M2");
    assert_eq!(t.constituents[0].speed_deg_per_hr, 28.9841042);
    assert_eq!(t.equilibrium_deg(0, 2027).unwrap(), 200.0);
    assert_eq!(t.equilibrium_deg(2, 2028).unwrap(), 30.5);
    assert!((t.node_factor(2, 2027).unwrap() - 0.91).abs() < 1e-6);
    assert!(matches!(
        t.node_factor(0, 2029),
        Err(TideError::YearOutOfRange { year: 2029 })
    ));
}

#[test]
fn feet_and_knots2_units() {
    let (f, errs) = open_idx("feet_knots2.IDX");
    assert!(errs.is_empty(), "{errs:?}");
    let feet = by_name(&f, "Feetville, Footland");
    assert_eq!(feet.units, Units::Feet);
    assert_eq!(feet.kind, StationKind::Tide);
    let sq = by_name(&f, "Squid Narrows Current");
    assert_eq!(sq.units, Units::KnotsSquared);
    assert_eq!(sq.kind, StationKind::Current);
    let side = by_name(&f, "Squid Side Current");
    assert_eq!(side.units, Units::KnotsSquared);
    assert_eq!(side.kind, StationKind::Current);
    assert_eq!(side.flood_dir_deg, Some(90.0));
    assert_eq!(side.ebb_dir_deg, Some(270.0));
    let StationDetail::Subordinate(o) = &side.detail else {
        panic!()
    };
    assert_eq!(o.reference, 1);
    assert_eq!(o.high_time_min, -30);
    assert_eq!(o.high_mul, 1.5);
    // Reference name matches without regard to case; 361 is "not set".
    let eddy = by_name(&f, "Strait Eddy Current");
    assert_eq!(eddy.units, Units::Knots);
    assert_eq!(eddy.flood_dir_deg, None);
    assert_eq!(eddy.ebb_dir_deg, Some(45.0));
    let StationDetail::Subordinate(o) = &eddy.detail else {
        panic!()
    };
    assert_eq!(o.reference, 3);
    assert_eq!(eddy.zone, "America/St_Johns");
    let strait = by_name(&f, "Plain Knot Strait Current");
    assert!(matches!(
        strait.detail,
        StationDetail::Reference {
            datum_offset: 0.1,
            meridian_s: -12600
        }
    ));
}

#[test]
fn hidden_reference_from_harmonic_block() {
    let (f, errs) = open_idx("hidden_ref.IDX");
    assert!(errs.is_empty(), "{errs:?}");
    let names: Vec<(&str, bool)> = f
        .stations()
        .iter()
        .map(|s| (s.name.as_str(), s.listed))
        .collect();
    assert_eq!(
        names,
        [
            ("Shown Harbour", true),
            ("Hidden Ref Sub", true),
            ("Second Sub", true),
            ("Lost Sub", true),
            ("Unlisted Harbour", false)
        ]
    );
    let hidden = &f.stations()[4];
    assert_eq!(hidden.record, 4);
    assert_eq!(hidden.zone, "Europe/Athens");
    assert_eq!(hidden.pos.lon, 3.5, "placed at the first subordinate");
    assert_eq!(hidden.pos.lat, 4.5);
    assert_eq!(hidden.flood_dir_deg, None);
    assert!(matches!(
        hidden.detail,
        StationDetail::Reference {
            datum_offset: 2.0,
            meridian_s: 7200
        }
    ));
    assert_eq!(f.constants(4).unwrap().amplitude, [0.9, 0.4, 0.2]);
    for name in ["Hidden Ref Sub", "Second Sub"] {
        let StationDetail::Subordinate(o) = &by_name(&f, name).detail else {
            panic!()
        };
        assert_eq!(o.reference, 4, "{name}");
        assert_eq!(by_name(&f, name).zone, "Europe/Athens");
    }
    let StationDetail::Subordinate(o) = &by_name(&f, "Lost Sub").detail else {
        panic!()
    };
    assert_eq!(o.reference, usize::MAX);
    assert!(f.stations().iter().take(4).all(|s| s.listed));
}

#[test]
fn bad_line_reported_rest_load() {
    let (f, errs) = open_idx("bad_line.IDX");
    assert_eq!(errs.len(), 1, "{errs:?}");
    match &errs[0] {
        TideError::Format { file, place, .. } => {
            assert!(file.ends_with("bad_line.IDX"));
            assert_eq!(*place, Place::Line(3));
        }
        e => panic!("{e:?}"),
    }
    assert!(errs[0].to_string().contains("bad_line.IDX, line 3"));
    let names: Vec<&str> = f.stations().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Alpha", "Beta"]);
}

#[test]
fn missing_harmonic_file() {
    let dir = tempfile::tempdir().unwrap();
    let idx = dir.path().join("lonely.IDX");
    std::fs::copy(fixture("small.IDX"), &idx).unwrap();
    let e = IdxFile::open(&idx).expect_err("no HARMONIC file");
    let text = e.to_string();
    assert!(text.contains("lonely.IDX"), "{text}");
    assert!(text.contains("HARMONIC file not found"), "{text}");
    assert!(open_data_file(&idx).is_err());
}

#[test]
fn detect_by_content() {
    let dir = tempfile::tempdir().unwrap();
    let ticon = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/ticon/ticon-europe-global.tcd");
    let dat = dir.path().join("x.dat");
    std::fs::copy(&ticon, &dat).unwrap();
    let (f, errs) = open_data_file(&dat).unwrap();
    assert!(errs.is_empty());
    assert!(matches!(f, DataFile::Tcd(_)));
    assert!(!f.stations().is_empty());
    assert!(f.tables().years().contains(&2026));
    // A TCD named .idx is still a TCD.
    let tricky = dir.path().join("y.idx");
    std::fs::copy(&ticon, &tricky).unwrap();
    assert!(matches!(
        open_data_file(&tricky).unwrap().0,
        DataFile::Tcd(_)
    ));

    // IDX by extension, any case, with its HARMONIC file.
    let idx = copy_pair(dir.path(), "small", "up");
    let (f, errs) = open_data_file(&idx).unwrap();
    assert!(errs.is_empty());
    assert!(matches!(f, DataFile::Idx(_)));
    assert_eq!(f.stations().len(), 5);
    assert_eq!(f.constants(0).unwrap().amplitude.len(), 3);
    let lower = dir.path().join("low.idx");
    std::fs::copy(fixture("small.IDX"), &lower).unwrap();
    std::fs::copy(fixture("small"), dir.path().join("low")).unwrap();
    assert!(matches!(
        open_data_file(&lower).unwrap().0,
        DataFile::Idx(_)
    ));

    // No `.idx` hint and not a TCD: refused.
    let txt = dir.path().join("x.txt");
    std::fs::copy(fixture("small.IDX"), &txt).unwrap();
    std::fs::copy(fixture("small"), dir.path().join("x")).unwrap();
    let e = open_data_file(&txt).expect_err("not a tide file");
    assert!(e.to_string().contains("not a tide file"), "{e}");
    assert!(e.to_string().contains("x.txt"), "{e}");

    // Random bytes, empty file, missing file.
    let mut x = 0x9e3779b97f4a7c15u64;
    let rnd: Vec<u8> = (0..4096)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    let r = dir.path().join("r.bin");
    std::fs::write(&r, &rnd).unwrap();
    assert!(open_data_file(&r).is_err());
    let r2 = dir.path().join("r2.IDX");
    std::fs::write(&r2, &rnd).unwrap();
    std::fs::write(dir.path().join("r2"), &rnd).unwrap();
    assert!(open_data_file(&r2).is_err());
    let empty = dir.path().join("empty.dat");
    std::fs::write(&empty, b"").unwrap();
    let e = open_data_file(&empty).expect_err("empty");
    assert!(e.to_string().contains("not a tide file"), "{e}");
    assert!(open_data_file(&dir.path().join("nope.dat")).is_err());
}

#[test]
fn bad_lines_each_reported() {
    let dir = tempfile::tempdir().unwrap();
    let idx = "\
TTst:Bd:: 5.0 6.0 0:0 Alpha
TTst:Bd:: 5.0 95.0 0:0 Alpha Far North
TTst:Bd:: 5.0 6.0 0:0 Orphan
kTst:Bd:: 5.0 6.0 0:0 Strange
tTst:Bd:: 5.0 6.0 0:0 Sub without offsets
tTst:Bd:: 5.0 6.0 0:0 Sub with bad offsets
&1 2 3
tTst:Bd:: 5.0 6.0 0:0 Late Sub
&0 1 0 0 1 0 5 1 Alpha
";
    let p = write_pair(dir.path(), idx, BLOCK_A);
    let (f, errs) = IdxFile::open(&p).unwrap();
    let lines: Vec<usize> = errs
        .iter()
        .map(|e| match e {
            TideError::Format {
                place: Place::Line(n),
                ..
            } => *n,
            e => panic!("{e:?}"),
        })
        .collect();
    assert_eq!(lines, [2, 3, 4, 5, 7], "{errs:?}");
    let names: Vec<&str> = f.stations().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Alpha", "Late Sub"]);
}

#[test]
fn alternate_zone_name_form_and_big_offsets() {
    let dir = tempfile::tempdir().unwrap();
    let idx = "\
TTst:Bd:: 5.0 6.0 0:0 Alpha
tTst:Bd:: 5.0 6.0 0:0 Zoned Sub
&0 1 0 0 1 0 5 Asia/Tokyo 1 Alpha
tTst:Bd:: 5.0 6.0 0:0 Way Off
&5000 1 0 0 1 0 5 1 Alpha
";
    let p = write_pair(dir.path(), idx, BLOCK_A);
    let (f, errs) = IdxFile::open(&p).unwrap();
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].to_string().contains("line 5"), "{errs:?}");
    let z = by_name(&f, "Zoned Sub");
    assert_eq!(z.zone, "Asia/Tokyo");
    let StationDetail::Subordinate(o) = &z.detail else {
        panic!()
    };
    assert_eq!(o.reference, 0);
    assert_eq!(f.stations().len(), 2);
}

#[test]
fn harmonic_file_problems() {
    let dir = tempfile::tempdir().unwrap();
    let idx =
        "TTst:Bd:: 5.0 6.0 0:0 Alpha\nTTst:Bd:: 5.0 6.0 0:0 Beta\nTTst:Bd:: 5.0 6.0 0:0 Gamma\n";
    // Alpha has an unreadable constituent line and Beta an unknown unit: both
    // dropped with errors naming the HARMONIC file; Gamma still loads.
    let blocks = "Alpha\n00:00 :UTC\n1.0 meters\nM2 1.0 0\nS2 oops 0\nK1 1.0 0\n\
Beta\n00:00 :UTC\n1.0 furlongs\nM2 1.0 0\nS2 1.0 0\nK1 1.0 0\n\
Gamma\n00:00 :UTC\n1.0 meters\nM2 1.0 0\nS2 1.0 0\nK1 1.0 0\n";
    let base = tables_text().lines().count();
    let p = write_pair(dir.path(), idx, blocks);
    let (f, errs) = IdxFile::open(&p).unwrap();
    let text: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
    assert!(
        text.iter()
            .any(|t| t.contains(&format!("/t, line {}", base + 5))),
        "{text:?}"
    );
    assert!(
        text.iter()
            .any(|t| t.contains(&format!("/t, line {}", base + 9))),
        "{text:?}"
    );
    assert!(text.iter().any(|t| t.contains("t.IDX, line 1")), "{text:?}");
    let names: Vec<&str> = f.stations().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Gamma"]);
}

#[test]
fn bad_tables_are_whole_file_errors() {
    let dir = tempfile::tempdir().unwrap();
    let idx = dir.path().join("h.IDX");
    std::fs::write(&idx, "TTst:Bd:: 5.0 6.0 0:0 Alpha\n").unwrap();
    let h = dir.path().join("h");
    for text in [
        "".to_string(),
        "# only a comment\n".to_string(),
        "0\n".to_string(),
        "999999999\nM2 1\n".to_string(),
        "1\nM2 1\n2026\n999999999\nM2\n1 2 3\n".to_string(),
        "2\nM2 1\nS2 2\n2026\n3\nM2\n1 2 3\nS2\n1 2\n".to_string(),
        "1\nM2 1\n2026\n3\nM2\n1 2 3\n*END*\n3\nM2\n1 2\n".to_string(),
    ] {
        std::fs::write(&h, &text).unwrap();
        let e = IdxFile::open(&idx).expect_err(&text);
        assert!(e.to_string().contains('h'), "{e}");
    }
}

#[test]
fn zero_stations_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let p = write_pair(dir.path(), "# nothing\n", BLOCK_A);
    assert!(IdxFile::open(&p).is_err());
}

#[test]
fn damaged_files_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    let idx_text = std::fs::read(fixture("small.IDX")).unwrap();
    let harm = std::fs::read(fixture("small")).unwrap();
    let idx = dir.path().join("d.IDX");
    let h = dir.path().join("d");
    // Every truncation of each file, and a byte mangled at every position.
    for n in 0..=idx_text.len() {
        std::fs::write(&h, &harm).unwrap();
        std::fs::write(&idx, &idx_text[..n]).unwrap();
        let _ = IdxFile::open(&idx);
    }
    std::fs::write(&idx, &idx_text).unwrap();
    for n in 0..=harm.len() {
        std::fs::write(&h, &harm[..n]).unwrap();
        if let Ok((f, _)) = IdxFile::open(&idx) {
            for s in f.stations() {
                let _ = f.constants(s.record);
            }
        }
    }
    for i in 0..harm.len() {
        let mut m = harm.clone();
        m[i] = 0xff;
        std::fs::write(&h, &m).unwrap();
        let _ = IdxFile::open(&idx);
    }
    std::fs::write(&h, &harm).unwrap();
    for i in 0..idx_text.len() {
        let mut m = idx_text.clone();
        m[i] = 0xff;
        std::fs::write(&idx, &m).unwrap();
        let _ = IdxFile::open(&idx);
    }
}

#[test]
fn constants_fail_cleanly_if_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let idx = copy_pair(dir.path(), "small", "c");
    let (f, _) = IdxFile::open(&idx).unwrap();
    std::fs::write(dir.path().join("c"), "gone").unwrap();
    assert!(f.constants(0).is_err());
    std::fs::remove_file(dir.path().join("c")).unwrap();
    assert!(f.constants(0).is_err());
}

#[test]
#[ignore = "needs DHRUVA_TEST_TIDES"]
fn harmonics_no_us_loads() {
    let Ok(dir) = std::env::var("DHRUVA_TEST_TIDES") else {
        panic!("set DHRUVA_TEST_TIDES to the folder with HARMONICS_NO_US");
    };
    let p = Path::new(&dir).join("HARMONICS_NO_US.IDX");
    let (f, errs) = IdxFile::open(&p).expect("opens");
    eprintln!("{} stations, {} bad lines", f.stations().len(), errs.len());
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for e in &errs {
        let m = match e {
            TideError::Format { msg, .. } => msg.split(['"', '(']).next().unwrap_or("").to_string(),
            e => e.to_string(),
        };
        *kinds.entry(m).or_default() += 1;
    }
    eprintln!("bad lines by kind: {kinds:#?}");
    assert!(f.stations().len() > 3000, "{}", f.stations().len());
    let agvik = f
        .stations()
        .iter()
        .find(|s| s.name.starts_with("Agvik Island"))
        .expect("Agvik Island");
    assert_eq!(agvik.zone, "America/Montreal");
    let missing = f
        .stations()
        .iter()
        .filter(|s| matches!(&s.detail, StationDetail::Subordinate(o) if o.reference == usize::MAX))
        .count();
    eprintln!("{missing} subordinates without a reference");
    assert!(missing <= 10, "{missing} subordinates without a reference");
    let hidden = f.stations().iter().filter(|s| !s.listed).count();
    eprintln!("{hidden} hidden references");
    let currents = f
        .stations()
        .iter()
        .filter(|s| s.kind == StationKind::Current)
        .count();
    eprintln!("{currents} currents");
    for s in f
        .stations()
        .iter()
        .filter(|s| matches!(s.detail, StationDetail::Reference { .. }))
        .take(300)
    {
        assert_eq!(
            f.constants(s.record).unwrap().amplitude.len(),
            f.tables().constituents.len()
        );
    }
}
