// SPDX-License-Identifier: GPL-3.0-or-later
//! The HARMONIC/IDX writer used by the dev example `tcd_to_idx`: a station
//! written and read back predicts the same as in the TCD file.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::unix_s;
use dhruva_tides::{
    Curve, DataFile, ReferencePredictor, StationDetail, TideError, open_data_file, write_idx_pair,
};

fn xtide_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/xtide/harmonics-dwf-20251228-free.tcd")
}

fn reference_record(f: &DataFile, id: &str) -> usize {
    f.stations()
        .iter()
        .find(|s| s.station_id == id && matches!(s.detail, StationDetail::Reference { .. }))
        .unwrap_or_else(|| panic!("reference {id}"))
        .record
}

fn predictor(f: &DataFile, record: usize) -> ReferencePredictor {
    let s = &f.stations()[record];
    let c = f.constants(record).expect("constants");
    ReferencePredictor::new(Arc::clone(f.tables()), s, Arc::new(c)).expect("predictor")
}

#[test]
fn written_idx_predicts_like_the_tcd() {
    let (tcd, _) = open_data_file(&xtide_path()).expect("opens");
    // A tide station (metres or feet) and a current station.
    for id in ["9414290", "8518750", "SFB1202_17"] {
        let record = reference_record(&tcd, id);
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("one");
        write_idx_pair(&tcd, record, 2026..=2028, &out).expect("writes");
        assert!(out.is_file());
        let idx = dir.path().join("one.IDX");
        assert!(idx.is_file());
        let (back, errs) = open_data_file(&idx).expect("reads back");
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(back.stations().len(), 1);
        assert_eq!(back.stations()[0].name, tcd.stations()[record].name);
        assert_eq!(back.stations()[0].units, tcd.stations()[record].units);
        assert_eq!(back.stations()[0].kind, tcd.stations()[record].kind);
        let (mut a, mut b) = (predictor(&tcd, record), predictor(&back, 0));
        let mut worst = 0.0_f64;
        // Spread over the three years and across both New Years inside them.
        // Within an hour of the ends of the written years the TCD blends in
        // the neighbouring year and the pair cannot, so those are left out.
        for i in 0..400 {
            let t = unix_s(2026, 1, 1, 2, 0) + i * 189_011 % (3 * 365 * 86_400 - 14_400);
            worst = worst.max((a.value(t).unwrap() - b.value(t).unwrap()).abs());
            worst = worst.max((a.slope(t).unwrap() - b.slope(t).unwrap()).abs());
        }
        for edge in [unix_s(2027, 1, 1, 0, 0), unix_s(2028, 1, 1, 0, 0)] {
            for d in [-3000, -1, 0, 1, 2999] {
                let t = edge + d;
                worst = worst.max((a.value(t).unwrap() - b.value(t).unwrap()).abs());
            }
        }
        println!("{id}: worst difference {worst}");
        assert!(worst < 1e-6, "{id}: {worst}");
        // Outside the written years there is no prediction.
        let t = unix_s(2030, 6, 1, 0, 0);
        assert!(matches!(
            b.value(t),
            Err(TideError::YearOutOfRange { year: 2030 })
        ));
    }
}

#[test]
fn only_non_zero_constituents_are_written() {
    let (tcd, _) = open_data_file(&xtide_path()).expect("opens");
    let record = reference_record(&tcd, "9414290");
    let n_all = tcd.tables().constituents.len();
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("sf");
    write_idx_pair(&tcd, record, 2027..=2027, &out).expect("writes");
    let (back, _) = open_data_file(&dir.path().join("sf.IDX")).expect("reads");
    assert!(back.tables().constituents.len() < n_all);
    assert_eq!(back.tables().first_year, 2027);
    assert_eq!(back.tables().years(), 2027..=2027);
}

#[test]
fn bad_requests_are_errors() {
    let (tcd, _) = open_data_file(&xtide_path()).expect("opens");
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("x");
    let sub = tcd
        .stations()
        .iter()
        .find(|s| matches!(s.detail, StationDetail::Subordinate(_)))
        .expect("a subordinate")
        .record;
    assert!(write_idx_pair(&tcd, sub, 2026..=2027, &out).is_err());
    let record = reference_record(&tcd, "9414290");
    assert!(write_idx_pair(&tcd, record, 1600..=1601, &out).is_err());
    assert!(
        write_idx_pair(
            &tcd,
            record,
            std::ops::RangeInclusive::new(2027, 2026),
            &out
        )
        .is_err()
    );
    assert!(write_idx_pair(&tcd, usize::MAX, 2026..=2027, &out).is_err());
}
