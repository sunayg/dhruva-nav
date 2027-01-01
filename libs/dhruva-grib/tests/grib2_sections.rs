// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for message scanning and GRIB2 section decoding.
//!
//! No `wgrib2` was available, so the expected metadata below is derived from
//! the GRIB2 specification (WMO FM 92, code tables 4.1, 4.2, 4.4, 4.5) and
//! from the bytes of the fixture. The fixture holds five messages:
//! PRMSL, UGRD, VGRD, then two APCP accumulations (18-24 h and 0-24 h),
//! in that order.

use grib::{GridDef, Level, MsgError, Quantity, RawMessage, decode_grib2_meta, quantity, scan};
use proptest::prelude::*;

const FIXTURE: &[u8] = include_bytes!("../testdata/nomads_gfs_f024_10x10.grb2");

/// (offset, length) of each message in the fixture, read from the bytes.
fn spans() -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut p = 0;
    while p + 16 <= FIXTURE.len() {
        let len = u64::from_be_bytes(FIXTURE[p + 8..p + 16].try_into().unwrap()) as usize;
        out.push((p, len));
        p += len;
    }
    out
}

fn ok_messages(bytes: &[u8]) -> Vec<RawMessage<'_>> {
    scan(bytes).into_iter().map(|r| r.unwrap()).collect()
}

#[test]
fn scan_finds_three_messages_in_nomads_sample() {
    let s = spans();
    let (off, len) = s[2];
    let three = &FIXTURE[..off + len];
    let msgs = scan(three);
    assert_eq!(msgs.len(), 3);
    for (i, m) in msgs.iter().enumerate() {
        let m = m.as_ref().unwrap();
        assert_eq!(m.edition, 2);
        assert_eq!(m.offset, s[i].0);
        assert_eq!(m.bytes.len(), s[i].1);
        assert_eq!(m.index, i);
    }
}

#[test]
fn scan_finds_all_five_messages_in_whole_fixture() {
    assert_eq!(ok_messages(FIXTURE).len(), 5);
}

#[test]
fn scan_skips_truncated_message_and_keeps_the_rest() {
    let s = spans();
    let mut buf = Vec::new();
    buf.extend_from_slice(&FIXTURE[s[0].0..s[0].0 + s[0].1]);
    // Message 2 loses its last 100 bytes.
    buf.extend_from_slice(&FIXTURE[s[1].0..s[1].0 + s[1].1 - 100]);
    buf.extend_from_slice(&FIXTURE[s[2].0..s[2].0 + s[2].1]);
    let r = scan(&buf);
    assert_eq!(r.len(), 3);
    assert!(r[0].is_ok());
    let e: &MsgError = r[1].as_ref().unwrap_err();
    assert_eq!(e.index, 1);
    assert!(e.to_string().starts_with("message 2:"), "{e}");
    let third = r[2].as_ref().unwrap();
    assert_eq!(third.index, 2);
    assert_eq!(third.bytes.len(), s[2].1);
}

#[test]
fn scan_reports_message_cut_at_end_of_file() {
    let s = spans();
    let cut = &FIXTURE[..s[1].0 + 50];
    let r = scan(cut);
    assert_eq!(r.len(), 2);
    assert!(r[0].is_ok());
    assert!(r[1].is_err());
}

#[test]
fn scan_reports_unknown_edition() {
    let mut buf = FIXTURE[..spans()[0].1].to_vec();
    buf[7] = 3;
    let r = scan(&buf);
    assert_eq!(r.len(), 1);
    assert!(r[0].is_err());
}

#[test]
fn scan_of_empty_and_garbage_is_empty() {
    assert!(scan(&[]).is_empty());
    assert!(scan(b"no messages here").is_empty());
}

proptest! {
    #[test]
    fn scan_never_panics_on_random_bytes(buf in proptest::collection::vec(any::<u8>(), 0..4096)) {
        for m in scan(&buf).into_iter().flatten() {
            let _ = decode_grib2_meta(&m);
        }
    }

    #[test]
    fn scan_and_meta_never_panic_on_damaged_fixture(
        edits in proptest::collection::vec((0usize..FIXTURE.len(), any::<u8>()), 1..12),
        cut in 0usize..FIXTURE.len(),
    ) {
        let mut buf = FIXTURE.to_vec();
        for (i, b) in edits {
            buf[i] = b;
        }
        buf.truncate(buf.len() - cut / 4);
        for m in scan(&buf).into_iter().flatten() {
            if let Ok(meta) = decode_grib2_meta(&m) {
                let _ = quantity(&meta);
            }
        }
    }
}

#[test]
fn meta_of_nomads_ugrd() {
    let msgs = ok_messages(FIXTURE);
    let meta = decode_grib2_meta(&msgs[1]).unwrap();
    // 2026-12-21 00:00 UTC, forecast hour 24.
    assert_eq!(meta.ref_time_ms, 1_797_811_200_000);
    assert_eq!(meta.product.discipline, 0);
    assert_eq!(meta.product.category, 2);
    assert_eq!(meta.product.number, 2);
    assert_eq!(
        meta.product.level,
        Level {
            kind: 103,
            value: 10.0
        }
    );
    assert_eq!(
        meta.product.forecast_end_ms,
        meta.ref_time_ms + 24 * 3_600_000
    );
    assert_eq!(meta.product.interval, None);
    assert_eq!(meta.product.ensemble, None);
    match meta.grid {
        GridDef::LatLon {
            ni,
            nj,
            lat1,
            lon1,
            lat2,
            lon2,
            di,
            dj,
            scan,
        } => {
            assert_eq!((ni, nj), (41, 41));
            assert!((di - 0.25).abs() < 1e-9 && (dj - 0.25).abs() < 1e-9);
            assert!((lat1 - 40.0).abs() < 1e-9 && (lat2 - 50.0).abs() < 1e-9);
            // NOMADS writes longitudes as 0..360: -10 is 350, and the east edge
            // (0 degrees) is written as 0. Callers normalise (Task A6).
            assert!((lon1 - 350.0).abs() < 1e-9 && lon2.abs() < 1e-9);
            assert_eq!(scan & 0x40, 0x40, "points run south to north");
        }
        ref g => panic!("unexpected grid {g:?}"),
    }
    assert_eq!(meta.drs.template, 0);
    assert!(meta.bitmap.is_none());
    assert!(meta.data.end <= msgs[1].bytes.len());
    assert_eq!(quantity(&meta), Quantity::WindU);
    let v = decode_grib2_meta(&msgs[2]).unwrap();
    assert_eq!(quantity(&v), Quantity::WindV);
}

#[test]
fn meta_of_nomads_prmsl_is_msl_pressure() {
    let msgs = ok_messages(FIXTURE);
    let meta = decode_grib2_meta(&msgs[0]).unwrap();
    assert_eq!((meta.product.category, meta.product.number), (3, 1));
    assert_eq!(meta.product.level.kind, 101);
    assert_eq!(quantity(&meta), Quantity::PressureMsl);
}

#[test]
fn apcp_has_interval_and_quantity_rain_accum() {
    let msgs = ok_messages(FIXTURE);
    let meta = decode_grib2_meta(&msgs[3]).unwrap();
    assert_eq!((meta.product.category, meta.product.number), (1, 8));
    assert_eq!(quantity(&meta), Quantity::RainAccum);
    let h = 3_600_000;
    let t0 = meta.ref_time_ms;
    // Template 4.8: forecast time 18 h is the start, the interval ends at 24 h.
    assert_eq!(meta.product.interval, Some((t0 + 18 * h, t0 + 24 * h)));
    assert_eq!(meta.product.forecast_end_ms, t0 + 24 * h);
    // The fifth message is the 0-24 h accumulation.
    let whole = decode_grib2_meta(&msgs[4]).unwrap();
    assert_eq!(whole.product.interval, Some((t0, t0 + 24 * h)));
}

/// Build a copy of message `i` with its section 4 category/number changed.
fn with_codes(i: usize, discipline: u8, category: u8, number: u8) -> Vec<u8> {
    let (off, len) = spans()[i];
    let mut b = FIXTURE[off..off + len].to_vec();
    b[6] = discipline;
    // Section 4 starts at 109 (16 + 21 + 72); category is octet 10, number 11.
    assert_eq!(b[109 + 4], 4);
    b[109 + 9] = category;
    b[109 + 10] = number;
    b
}

#[test]
fn unknown_parameter_is_other_with_its_codes() {
    let b = with_codes(1, 0, 191, 99);
    let m = ok_messages(&b).remove(0);
    let meta = decode_grib2_meta(&m).unwrap();
    match quantity(&meta) {
        Quantity::Other(s) => {
            assert!(
                s.contains('0') && s.contains("191") && s.contains("99"),
                "{s}"
            );
        }
        q => panic!("{q:?}"),
    }
}

#[test]
fn wave_and_current_codes_map() {
    for (d, c, n, want) in [
        (10, 0, 3, Quantity::WaveHeight),
        (10, 0, 10, Quantity::WaveDirFrom),
        (10, 0, 11, Quantity::WavePeriod),
        (10, 1, 2, Quantity::CurrentU),
        (10, 1, 3, Quantity::CurrentV),
        (0, 2, 22, Quantity::Gust),
        (0, 1, 7, Quantity::RainRate),
    ] {
        let b = with_codes(1, d, c, n);
        let m = ok_messages(&b).remove(0);
        let meta = decode_grib2_meta(&m).unwrap();
        assert_eq!(quantity(&meta), want, "{d}.{c}.{n}");
    }
}

#[test]
fn unsupported_product_template_is_named_error() {
    let (off, len) = spans()[1];
    let mut b = FIXTURE[off..off + len].to_vec();
    b[109 + 7] = 0;
    b[109 + 8] = 31; // template 4.31
    let m = ok_messages(&b).remove(0);
    let e = decode_grib2_meta(&m).unwrap_err();
    assert!(e.reason.contains("4.31"), "{}", e.reason);
}

#[test]
fn unsupported_grid_template_is_reported_not_fatal() {
    let (off, len) = spans()[1];
    let mut b = FIXTURE[off..off + len].to_vec();
    b[37 + 12] = 0;
    b[37 + 13] = 20; // template 3.20 polar stereographic
    let m = ok_messages(&b).remove(0);
    let meta = decode_grib2_meta(&m).unwrap();
    assert_eq!(meta.grid, GridDef::Unsupported(20));
}

#[test]
fn drs_reports_packing_template() {
    let (off, len) = spans()[1];
    let mut b = FIXTURE[off..off + len].to_vec();
    // Section 5 starts at 143; template number is octets 10-11.
    b[143 + 9] = 0;
    b[143 + 10] = 40;
    let m = ok_messages(&b).remove(0);
    assert_eq!(decode_grib2_meta(&m).unwrap().drs.template, 40);
}
