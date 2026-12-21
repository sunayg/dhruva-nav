// SPDX-License-Identifier: GPL-3.0-or-later
//! Header and table reading on the two shipped TCD files, and on bad input.

use std::path::{Path, PathBuf};

use dhruva_tides::{TideError, is_tcd, read_tables};

fn data(rel: &str) -> (PathBuf, Vec<u8>) {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join(rel);
    let bytes = std::fs::read(&p).expect("shipped data file");
    (p, bytes)
}

/// `[KEY] = value` from the ASCII header, for cross-checks.
fn header_value(bytes: &[u8], key: &str) -> i64 {
    let text = String::from_utf8_lossy(&bytes[..4096.min(bytes.len())]).into_owned();
    let tag = format!("[{key}] = ");
    let line = text.lines().find(|l| l.starts_with(&tag)).expect("key");
    line[tag.len()..].trim().parse().expect("number")
}

#[test]
fn xtide_2025_header() {
    let (p, bytes) = data("xtide/harmonics-dwf-20251228-free.tcd");
    assert!(is_tcd(&bytes));
    let t = read_tables(&p, &bytes).expect("reads");
    assert_eq!(t.years(), 1700..=2100);
    assert_eq!(
        t.constituents.len() as i64,
        header_value(&bytes, "CONSTITUENTS")
    );
    let m2 = t
        .constituents
        .iter()
        .position(|c| c.name == "M2")
        .expect("M2");
    assert!((t.constituents[m2].speed_deg_per_hr - 28.9841042).abs() < 1e-6);
    let nf = t.node_factor(m2, 2027).expect("year");
    assert!(nf > 0.9 && nf < 1.1, "node factor {nf}");
    let eq = t.equilibrium_deg(m2, 2027).expect("year");
    assert!((0.0..=360.0).contains(&eq), "equilibrium {eq}");
    assert!(matches!(
        t.node_factor(m2, 2150),
        Err(TideError::YearOutOfRange { year: 2150 })
    ));
    assert_eq!(
        t.equilibrium_deg(m2, 1699).unwrap_err().to_string(),
        "No prediction for 1699 in this data"
    );
    assert!(t.node_factor(100_000, 2027).is_err());
}

#[test]
fn ticon_header() {
    let (p, bytes) = data("ticon/ticon-europe-global.tcd");
    let t = read_tables(&p, &bytes).expect("reads");
    assert_eq!(t.years(), 1700..=2100);
    assert!(t.constituents.iter().any(|c| c.name == "M2"));
}

fn assert_format_error(name: &str, bytes: &[u8]) {
    let p = PathBuf::from(name);
    match read_tables(&p, bytes) {
        Err(e @ TideError::Format { .. }) => {
            assert!(e.to_string().contains(name), "message: {e}");
            if let TideError::Format { file, .. } = &e {
                assert_eq!(file, &p);
            }
        }
        other => panic!("expected Format error, got {other:?}"),
    }
}

#[test]
fn zero_length_is_error() {
    assert_format_error("empty.tcd", &[]);
}

#[test]
fn truncated_header_is_error() {
    let (_, bytes) = data("xtide/harmonics-dwf-20251228-free.tcd");
    assert_format_error("cut.tcd", &bytes[..2000]);
}

#[test]
fn truncated_tables_is_error() {
    let (_, bytes) = data("xtide/harmonics-dwf-20251228-free.tcd");
    let header_size = header_value(&bytes, "HEADER SIZE") as usize;
    assert_format_error("cut2.tcd", &bytes[..header_size + 100]);
    // Cut inside the node-factor table too.
    assert_format_error("cut3.tcd", &bytes[..header_size + 200_000]);
}

#[test]
fn not_tcd_is_error() {
    assert!(!is_tcd(b"hello"));
    assert_format_error("hello.tcd", b"hello");
}
