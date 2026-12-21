// SPDX-License-Identifier: GPL-3.0-or-later
//! Station records and constants on the two shipped TCD files, and on bad input.

use std::path::{Path, PathBuf};

use dhruva_tides::{Place, StationDetail, StationKind, StationRecord, TcdFile, TideError, Units};

fn data_path(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join(rel)
}

const XTIDE: &str = "xtide/harmonics-dwf-20251228-free.tcd";
const TICON: &str = "ticon/ticon-europe-global.tcd";

fn open(rel: &str) -> TcdFile {
    TcdFile::open(&data_path(rel)).expect("shipped file opens")
}

fn by_id<'a>(f: &'a TcdFile, id: &str) -> &'a StationRecord {
    f.stations()
        .iter()
        .find(|s| s.station_id == id)
        .unwrap_or_else(|| panic!("station {id}"))
}

/// The subordinate record with this id (an id can also name a reference).
fn sub_by_id<'a>(f: &'a TcdFile, id: &str) -> &'a StationRecord {
    f.stations()
        .iter()
        .find(|s| s.station_id == id && matches!(s.detail, StationDetail::Subordinate(_)))
        .unwrap_or_else(|| panic!("subordinate {id}"))
}

#[test]
fn xtide_counts() {
    let f = open(XTIDE);
    let s = f.stations();
    assert_eq!(s.len(), 8064);
    let refs = s
        .iter()
        .filter(|r| matches!(r.detail, StationDetail::Reference { .. }))
        .count();
    assert_eq!(refs, 4085);
    let tide_refs = s
        .iter()
        .filter(|r| {
            matches!(r.detail, StationDetail::Reference { .. }) && r.kind == StationKind::Tide
        })
        .count();
    assert_eq!(tide_refs, 1293);
    for (i, r) in s.iter().enumerate() {
        assert_eq!(r.record, i);
        if let StationDetail::Subordinate(o) = &r.detail {
            let target = s.get(o.reference).expect("reference in range");
            assert!(
                matches!(target.detail, StationDetail::Reference { .. }),
                "record {i} points at a non-reference"
            );
        }
    }
}

#[test]
fn san_francisco_record() {
    let f = open(XTIDE);
    let sf = by_id(&f, "9414290");
    assert_eq!(sf.record, 843);
    assert_eq!(sf.name, "San Francisco, San Francisco Bay, California");
    assert!((sf.pos.lat - 37.80631).abs() < 1e-5, "{}", sf.pos.lat);
    assert!((sf.pos.lon - -122.46589).abs() < 1e-5, "{}", sf.pos.lon);
    assert_eq!(sf.zone, "America/Los_Angeles");
    assert_eq!(sf.units, Units::Feet);
    assert_eq!(sf.kind, StationKind::Tide);
    assert!(!sf.units.is_current());
    assert_eq!(sf.flood_dir_deg, None);
    assert_eq!(sf.ebb_dir_deg, None);
    match &sf.detail {
        StationDetail::Reference {
            datum_offset,
            meridian_s,
        } => {
            assert!((datum_offset - 3.12).abs() < 1e-3, "{datum_offset}");
            assert_eq!(*meridian_s, 0);
        }
        other => panic!("expected reference, got {other:?}"),
    }
    let c = f.constants(sf.record).expect("constants");
    let n = f.tables().constituents.len();
    assert_eq!(c.amplitude.len(), n);
    assert_eq!(c.phase_deg.len(), n);
    let m2 = f
        .tables()
        .constituents
        .iter()
        .position(|c| c.name == "M2")
        .expect("M2");
    assert!(c.amplitude[m2] > 1.5, "M2 amplitude {}", c.amplitude[m2]);
    assert!(
        (0.0..360.0).contains(&c.phase_deg[m2]),
        "{}",
        c.phase_deg[m2]
    );
}

#[test]
fn oyster_point_offsets() {
    let f = open(XTIDE);
    let sf = by_id(&f, "9414290");
    let op = sub_by_id(&f, "9414392");
    let StationDetail::Subordinate(o) = &op.detail else {
        panic!("Oyster Point should be subordinate");
    };
    assert_eq!(o.reference, sf.record);
    assert_eq!(o.high_time_min, 41);
    assert_eq!(o.low_time_min, 60);
    assert!((o.high_mul - 1.23).abs() < 1e-9, "{}", o.high_mul);
    assert!((o.low_mul - 1.0).abs() < 1e-9, "{}", o.low_mul);
}

#[test]
fn ano_nuevo_zero_mul_is_one() {
    let f = open(XTIDE);
    let a = sub_by_id(&f, "9413878");
    let StationDetail::Subordinate(o) = &a.detail else {
        panic!("Ano Nuevo should be subordinate");
    };
    assert_eq!(o.low_time_min, -64);
    assert_eq!(o.high_time_min, -84);
    assert_eq!(o.low_mul, 1.0);
    assert_eq!(o.high_mul, 1.0);
    assert!((o.low_add - -0.1).abs() < 1e-9, "{}", o.low_add);
    assert!((o.high_add - -0.7).abs() < 1e-9, "{}", o.high_add);
}

#[test]
fn golden_gate_current() {
    let f = open(XTIDE);
    let g = by_id(&f, "SFB1202_17");
    assert_eq!(g.kind, StationKind::Current);
    assert_eq!(g.units, Units::Knots);
    assert!(g.units.is_current());
    assert_eq!(g.flood_dir_deg, Some(52.0));
    assert_eq!(g.ebb_dir_deg, Some(238.0));
}

#[test]
fn ticon_counts() {
    let f = open(TICON);
    let s = f.stations();
    assert_eq!(s.len(), 1690);
    let refs = s
        .iter()
        .filter(|r| matches!(r.detail, StationDetail::Reference { .. }))
        .count();
    assert_eq!(refs, 1682);
    assert!(s.iter().all(|r| r.units == Units::Metres));
    let b = by_id(&f, "9812501");
    match &b.detail {
        StationDetail::Reference { datum_offset, .. } => {
            assert!((datum_offset - 2.569).abs() < 1e-3, "{datum_offset}");
        }
        other => panic!("expected reference, got {other:?}"),
    }
}

#[test]
fn constants_of_a_subordinate_is_an_error() {
    let f = open(XTIDE);
    let op = sub_by_id(&f, "9414392");
    assert!(matches!(
        f.constants(op.record),
        Err(TideError::InvalidInput(_))
    ));
    assert!(matches!(
        f.constants(1_000_000),
        Err(TideError::NotFound(_) | TideError::InvalidInput(_))
    ));
}

// ---- failure paths -------------------------------------------------------

fn write_tmp(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let p = dir.path().join(name);
    std::fs::write(&p, bytes).expect("write");
    p
}

fn expect_record_error(r: Result<TcdFile, TideError>, name: &str) {
    match r {
        Err(e @ TideError::Format { .. }) => {
            assert!(e.to_string().contains(name), "message: {e}");
            let TideError::Format { place, .. } = &e else {
                unreachable!()
            };
            assert!(matches!(place, Place::Record(_)), "place {place:?}");
        }
        Err(other) => panic!("expected Format error, got {other:?}"),
        Ok(_) => panic!("expected an error"),
    }
}

#[test]
fn truncated_in_records() {
    let bytes = std::fs::read(data_path(XTIDE)).expect("read");
    let dir = tempfile::tempdir().expect("tmp");
    let start = open(XTIDE).first_record_offset() as usize;
    let cut = start + (bytes.len() - start) / 2 + 3;
    let p = write_tmp(&dir, "cut_records.tcd", &bytes[..cut]);
    expect_record_error(TcdFile::open(&p), "cut_records.tcd");
}

#[test]
fn record_count_too_big() {
    let bytes = std::fs::read(data_path(XTIDE)).expect("read");
    let header_size = 4096;
    let text = String::from_utf8_lossy(&bytes[..header_size])
        .trim_end_matches('\0')
        .to_string();
    let patched = text.replace(
        "[NUMBER OF RECORDS] = 8064",
        "[NUMBER OF RECORDS] = 99999999",
    );
    assert_ne!(patched, text);
    let mut v = patched.into_bytes();
    assert!(v.len() <= header_size);
    v.resize(header_size, 0);
    v.extend_from_slice(&bytes[header_size..]);
    let dir = tempfile::tempdir().expect("tmp");
    let p = write_tmp(&dir, "too_many.tcd", &v);
    expect_record_error(TcdFile::open(&p), "too_many.tcd");
}

fn xorshift(state: &mut u64) -> u8 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state >> 24) as u8
}

#[test]
fn random_bytes_after_header() {
    let bytes = std::fs::read(data_path(XTIDE)).expect("read");
    let start = open(XTIDE).first_record_offset() as usize;
    let mut v = bytes[..start].to_vec();
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    v.extend((0..50_000).map(|_| xorshift(&mut s)));
    let dir = tempfile::tempdir().expect("tmp");
    let p = write_tmp(&dir, "random.tcd", &v);
    assert!(TcdFile::open(&p).is_err());
}

#[test]
fn fuzz_style_truncations() {
    let bytes = std::fs::read(data_path(TICON)).expect("read");
    let p = Path::new("prefix.tcd");
    let mut n = 0;
    for len in (0..bytes.len()).step_by(9973) {
        // Any result is fine; a panic is not.
        let _ = TcdFile::from_bytes(p, &bytes[..len]);
        n += 1;
    }
    assert!(n > 90);
}

#[test]
fn missing_file_is_io_error() {
    let e = TcdFile::open(Path::new("/nonexistent/x.tcd"))
        .err()
        .expect("error");
    assert!(matches!(e, TideError::Io { .. }));
}
