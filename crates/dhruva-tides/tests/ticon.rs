// SPDX-License-Identifier: GPL-3.0-or-later
//! The TICON file against NOAA's official predictions for Balboa, Panama
//! (ruling 16: XTide is not run), and a mutation test of the TCD parser.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{noaa_hilo, unix_s};
use dhruva_tides::{
    DataFile, EventKind, StationDetail, StationRecord, TcdFile, build_curve, open_data_file,
};

fn ticon_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/ticon/ticon-europe-global.tcd")
}

fn is_balboa(s: &StationRecord) -> bool {
    s.name.contains("Balboa") && (s.pos.lat - 8.96).abs() < 0.2 && (s.pos.lon + 79.57).abs() < 0.2
}

/// MSL minus MLLW at Balboa, from NOAA's datums for 9812501 (metres).
fn msl_above_mllw() -> f64 {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/noaa/balboa_9812501_datums.json");
    let j: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(p).expect("read")).expect("json");
    let datum = |name: &str| {
        j["datums"]
            .as_array()
            .and_then(|a| a.iter().find(|d| d["name"] == name))
            .and_then(|d| d["value"].as_f64())
            .unwrap_or_else(|| panic!("datum {name}"))
    };
    datum("MSL") - datum("MLLW")
}

#[test]
fn balboa_high_low_near_noaa() {
    let (file, errs) = open_data_file(&ticon_path()).expect("opens");
    assert!(errs.is_empty());
    let DataFile::Tcd(_) = &file else {
        panic!("TICON is a TCD file")
    };
    let st = file.stations();
    // By NOAA id if the file carries it, else by name and position.
    let rec = st
        .iter()
        .find(|s| s.station_id == "9812501" && matches!(s.detail, StationDetail::Reference { .. }))
        .or_else(|| st.iter().find(|s| is_balboa(s)))
        .expect("Balboa in the TICON file");
    println!(
        "Balboa record {}: {:?} id {:?} at {:?}",
        rec.record, rec.name, rec.station_id, rec.pos
    );
    let StationDetail::Reference { datum_offset, .. } = rec.detail else {
        panic!("Balboa is a reference station")
    };
    let mut curve = build_curve(file.tables(), st, rec.record, &|r| {
        Ok(Arc::new(file.constants(r)?))
    })
    .expect("curve");
    let (a, b) = (unix_s(2027, 1, 1, 0, 0), unix_s(2027, 2, 1, 0, 0));
    let got = curve.events(a, b).expect("events");
    let want = noaa_hilo("balboa_9812501_hilo.json");
    assert_eq!(want.len(), got.len(), "event counts differ");
    let mut worst_t = 0_i64;
    let mut diffs = Vec::new();
    for (w, g) in want.iter().zip(&got) {
        let kind = if w.1 == 'H' {
            EventKind::High
        } else {
            EventKind::Low
        };
        assert_eq!(kind, g.kind, "kind at {}", w.0);
        worst_t = worst_t.max((w.0 - g.t_s).abs());
        diffs.push(g.value - w.2);
    }
    // NOAA heights are on MLLW, which sits `msl_above_mllw` below MSL.
    // Dhruva adds the record's datum offset to a harmonic sum around MSL, so
    // NOAA - Dhruva = (MSL - MLLW) - datum_offset. Check that, then compare
    // the heights without the bias.
    let bias = -diffs.iter().sum::<f64>() / diffs.len() as f64;
    let expected = msl_above_mllw() - datum_offset;
    let diffs: Vec<f64> = diffs.iter().map(|d| d + bias).collect();
    let worst_v = diffs.iter().map(|d| d.abs()).fold(0.0, f64::max);
    println!(
        "Balboa: {} events, datum offset {datum_offset:.3} m, bias (NOAA - Dhruva) {bias:.3} m, expected {expected:.3} m, worst time {worst_t} s, worst height {worst_v:.3} m",
        got.len()
    );
    assert!(
        (bias - expected).abs() <= 0.15,
        "bias {bias} m, expected (MSL - MLLW) - datum offset = {expected} m"
    );
    assert!(worst_t <= 600, "worst time error {worst_t} s");
    assert!(worst_v <= 0.15, "worst height error {worst_v} m");
}

fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// Mutations of the bytes after the ASCII header never panic `parse_bytes`.
/// Only the tables and the first records are used: that keeps an iteration
/// cheap and still reaches every part of the parser.
#[test]
fn parse_bytes_never_panics() {
    let bytes = std::fs::read(ticon_path()).expect("read");
    let file = TcdFile::from_bytes(Path::new("ticon.tcd"), &bytes).expect("parses");
    let marker = b"[END OF ASCII HEADER DATA]";
    let ascii_end = bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("end marker")
        + marker.len();
    let end = (file.first_record_offset() as usize + 20_000).min(bytes.len());
    let base = &bytes[..end];
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut ok = 0;
    for _ in 0..2000 {
        let mut v = base.to_vec();
        let flips = 1 + xorshift(&mut s) % 8;
        for _ in 0..flips {
            let at = ascii_end + (xorshift(&mut s) as usize) % (v.len() - ascii_end);
            match xorshift(&mut s) % 3 {
                0 => v[at] = xorshift(&mut s) as u8,
                1 => v[at] ^= 1 << (xorshift(&mut s) % 8),
                _ => v[at] = 0xff,
            }
        }
        // Any result is fine; a panic is not.
        ok += i32::from(dhruva_tides::parse_bytes("mutated.tcd", &v).is_ok());
    }
    println!("{ok} of 2000 mutations still parse");
}
