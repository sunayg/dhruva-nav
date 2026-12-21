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

fn ascii_end(bytes: &[u8]) -> usize {
    let marker = b"[END OF ASCII HEADER DATA]";
    bytes
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("end marker")
        + marker.len()
}

/// Flip a few bytes of `v` after `from`.
fn mutate(v: &mut [u8], from: usize, s: &mut u64) {
    let flips = 1 + xorshift(s) % 8;
    for _ in 0..flips {
        let at = from + (xorshift(s) as usize) % (v.len() - from);
        match xorshift(s) % 3 {
            0 => v[at] = xorshift(s) as u8,
            1 => v[at] ^= 1 << (xorshift(s) % 8),
            _ => v[at] = 0xff,
        }
    }
}

/// The file cut a few KB past record 0: the tables and the first records.
fn short_ticon() -> (Vec<u8>, usize) {
    let bytes = std::fs::read(ticon_path()).expect("read");
    let file = TcdFile::from_bytes(Path::new("ticon.tcd"), &bytes).expect("parses");
    let end = (file.first_record_offset() as usize + 3_000).min(bytes.len());
    let a = ascii_end(&bytes);
    (bytes[..end].to_vec(), a)
}

fn mutations_of_short_file(seed: u64) {
    let (base, a) = short_ticon();
    let mut s = seed;
    for _ in 0..1000 {
        let mut v = base.clone();
        mutate(&mut v, a, &mut s);
        // Any result is fine; a panic is not.
        let _ = dhruva_tides::parse_bytes("mutated.tcd", &v);
    }
}

// 2000 mutations after the ASCII header, in two halves so they run in
// parallel. Each parses the tables again, which is the cost.
#[test]
fn parse_bytes_never_panics() {
    mutations_of_short_file(0x9e37_79b9_7f4a_7c15);
}

#[test]
fn parse_bytes_never_panics_second_half() {
    mutations_of_short_file(0x1234_5678_9abc_def1);
}

/// The whole file, so that every record is decoded.
#[test]
fn parse_bytes_never_panics_whole_file() {
    let bytes = std::fs::read(ticon_path()).expect("read");
    let a = ascii_end(&bytes);
    let mut s = 0xdead_beef_cafe_f00du64;
    let mut ok = 0;
    for _ in 0..50 {
        let mut v = bytes.clone();
        mutate(&mut v, a, &mut s);
        ok += i32::from(dhruva_tides::parse_bytes("mutated.tcd", &v).is_ok());
    }
    println!("{ok} of 50 whole-file mutations still parse");
}

/// Every number in the ASCII header, replaced by 0, 1, huge, negative and
/// random values: counts and sizes drive the allocations. The file keeps its
/// length and the binary tables stay at `[HEADER SIZE]`: a longer line takes
/// room from the zero padding after the end marker, a shorter one adds zeros.
/// (`HEADER SIZE` itself is mutated too; its tables stay where they were.)
#[test]
fn header_numbers_never_panic() {
    let (base, a) = short_ticon();
    let tables_at = 4096;
    assert!(a < tables_at && base.len() > tables_at);
    let head = String::from_utf8_lossy(&base[..a]).into_owned();
    let mut s = 0x0bad_5eed_0bad_5eedu64;
    let (mut tried, mut ok, mut in_records) = (0, 0, 0);
    let mut pos = 0;
    for line in head.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let Some((key, val)) = line.trim_end().split_once("] = ") else {
            continue;
        };
        if val.trim().parse::<i64>().is_err() {
            continue;
        }
        let random = (xorshift(&mut s) % 100_000_000).to_string();
        let random_big = xorshift(&mut s).to_string();
        for new in [
            "0",
            "1",
            "4294967295",
            "99999999999",
            "9223372036854775807",
            "-1",
            "-99999999999",
            &random,
            &random_big,
        ] {
            let new_line = format!("{key}] = {new}\n");
            let mut v = Vec::with_capacity(base.len());
            v.extend_from_slice(&base[..start]);
            v.extend_from_slice(new_line.as_bytes());
            v.extend_from_slice(&base[pos..a]);
            // Back to the original length, from or into the zero padding
            // after "\n" that follows the end marker.
            let want = base.len();
            let new_a = start + new_line.len() + (a - pos);
            v.extend_from_slice(&base[a..]);
            if v.len() > want {
                let cut = v.len() - want;
                let from = new_a + 1;
                assert!(v[from..from + cut].iter().all(|&b| b == 0), "padding");
                v.drain(from..from + cut);
            } else {
                let at = new_a + 1;
                let pad = want - v.len();
                v.splice(at..at, std::iter::repeat_n(0u8, pad));
            }
            assert_eq!(v.len(), base.len());
            assert_eq!(&v[tables_at..], &base[tables_at..], "tables moved");
            // Any result is fine; a panic or a huge allocation is not.
            match dhruva_tides::parse_bytes("header.tcd", &v) {
                Ok(_) => ok += 1,
                Err(dhruva_tides::TideError::Format {
                    place: dhruva_tides::Place::Record(_),
                    ..
                }) => in_records += 1,
                Err(_) => {}
            }
            tried += 1;
        }
    }
    println!(
        "{tried} header variants: {ok} parse, {in_records} fail in a record, rest fail in the header or tables"
    );
    assert!(tried > 100, "found too few numeric keys: {tried}");
    assert!(ok + in_records > 50, "too few variants get past the header");
}
