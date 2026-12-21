// SPDX-License-Identifier: GPL-3.0-or-later
//! Subordinate stations: Oyster Point against NOAA, the current events of a
//! subordinate of Golden Gate, and bad reference records.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{noaa_hilo, unix_s};
use dhruva_tides::{
    Curve, DataFile, EventKind, StationDetail, StationKind, StationRecord, TideError, build_curve,
    find_events, open_data_file,
};

fn xtide_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data/xtide/harmonics-dwf-20251228-free.tcd")
}

fn open() -> DataFile {
    let (f, errs) = open_data_file(&xtide_path()).expect("opens");
    assert!(errs.is_empty());
    f
}

fn curve_of(
    file: &DataFile,
    stations: &[StationRecord],
    record: usize,
) -> Result<Box<dyn Curve + Send>, TideError> {
    build_curve(file.tables(), stations, record, &|r| {
        Ok(Arc::new(file.constants(r)?))
    })
}

// Limits fixed by the plan: 10 min and 0.15 m.
#[test]
fn oyster_point_high_low_near_noaa() {
    let file = open();
    let rec = file
        .stations()
        .iter()
        .find(|s| s.station_id == "9414392" && matches!(s.detail, StationDetail::Subordinate(_)))
        .expect("Oyster Point subordinate");
    let mut curve = curve_of(&file, file.stations(), rec.record).expect("curve");
    let (a, b) = (unix_s(2027, 1, 1, 0, 0), unix_s(2027, 2, 1, 0, 0));
    let got = curve.events(a, b).expect("events");
    let want = noaa_hilo("oyster_point_9414392_hilo.json");
    assert_eq!(want.len(), got.len(), "event counts differ");
    let (mut worst_t, mut worst_v) = (0_i64, 0.0_f64);
    let mut over = 0;
    for (w, g) in want.iter().zip(&got) {
        let kind = if w.1 == 'H' {
            EventKind::High
        } else {
            EventKind::Low
        };
        assert_eq!(kind, g.kind, "kind at {}", w.0);
        let dt = (w.0 - g.t_s).abs();
        let dv = (w.2 - g.value).abs();
        worst_t = worst_t.max(dt);
        worst_v = worst_v.max(dv);
        over += i32::from(dt > 600 || dv > 0.15);
    }
    println!("Oyster Point worst: {worst_t} s, {worst_v} m");
    assert!(
        over == 0,
        "{over} events over limit; worst {worst_t} s, {worst_v} m"
    );
}

#[test]
fn subordinate_current_events() {
    let file = open();
    let st = file.stations();
    let rec = st
        .iter()
        .find(|s| {
            s.kind == StationKind::Current
                && matches!(&s.detail, StationDetail::Subordinate(o)
                    if o.reference < st.len() && st[o.reference].station_id == "SFB1202_17"
                        && matches!(st[o.reference].detail, StationDetail::Reference { .. }))
        })
        .expect("a subordinate of SFB1202_17");
    let mut curve = curve_of(&file, st, rec.record).expect("curve");
    for day in 1..=7 {
        let (a, b) = (unix_s(2027, 1, day, 0, 0), unix_s(2027, 1, day + 1, 0, 0));
        let ev = curve.events(a, b).expect("events");
        assert!(!ev.is_empty(), "no events on 2027-01-{day:02}");
    }
    let ev = find_events(
        &mut *curve,
        unix_s(2027, 1, 1, 0, 0),
        unix_s(2027, 1, 8, 0, 0),
    )
    .expect("events");
    // Max events alternate flood/ebb with exactly one slack between them.
    let mut last_max: Option<EventKind> = None;
    let mut slacks = 0;
    for e in &ev {
        match e.kind {
            EventKind::Slack => slacks += 1,
            k @ (EventKind::MaxFlood | EventKind::MaxEbb) => {
                if let Some(prev) = last_max {
                    assert_ne!(prev, k, "two {k:?} in a row at {}", e.t_s);
                    assert_eq!(slacks, 1, "slacks between maxima at {}", e.t_s);
                }
                last_max = Some(k);
                slacks = 0;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(ev.len() >= 7 * 4, "only {} events in a week", ev.len());
}

#[test]
fn subordinate_with_bad_reference_errors() {
    let file = open();
    let st = file.stations();
    let sub = st
        .iter()
        .find(|s| matches!(s.detail, StationDetail::Subordinate(_)))
        .expect("a subordinate");
    let other_sub = st
        .iter()
        .find(|s| s.record != sub.record && matches!(s.detail, StationDetail::Subordinate(_)))
        .expect("another subordinate");
    let with_ref = |reference: usize| {
        let mut s = sub.clone();
        let StationDetail::Subordinate(o) = &mut s.detail else {
            unreachable!()
        };
        o.reference = reference;
        let mut all: Vec<StationRecord> = st.to_vec();
        all[sub.record] = s;
        all
    };
    for (what, reference) in [
        ("out of range", st.len() + 10),
        ("unknown (usize::MAX)", usize::MAX),
        ("itself", sub.record),
        ("another subordinate", other_sub.record),
    ] {
        let all = with_ref(reference);
        match curve_of(&file, &all, sub.record) {
            Err(TideError::MissingReference { station }) => assert_eq!(station, sub.name),
            Err(e) => panic!("{what}: wrong error {e}"),
            Ok(_) => panic!("{what}: built a curve"),
        }
    }
    // A record number outside the list is an error too, not a panic.
    assert!(matches!(
        curve_of(&file, st, st.len() + 5),
        Err(TideError::MissingReference { .. } | TideError::NotFound(_))
    ));
    // Other stations still predict.
    let reference = st
        .iter()
        .find(|s| matches!(s.detail, StationDetail::Reference { .. }))
        .expect("reference");
    assert!(curve_of(&file, st, reference.record).is_ok());
}

// The curve's own extrema lie near the published events, so markers and
// curve agree (weaker limit: 15 min).
#[test]
fn oyster_point_curve_extrema_near_events() {
    let file = open();
    let rec = file
        .stations()
        .iter()
        .find(|s| s.station_id == "9414392" && matches!(s.detail, StationDetail::Subordinate(_)))
        .expect("Oyster Point subordinate");
    let mut curve = curve_of(&file, file.stations(), rec.record).expect("curve");
    let (a, b) = (unix_s(2027, 1, 1, 0, 0), unix_s(2027, 1, 8, 0, 0));
    let events = curve.events(a, b).expect("events");
    let extrema = find_events(&mut *curve, a, b).expect("extrema");
    let mut worst = 0;
    for e in &events {
        let near = extrema
            .iter()
            .filter(|x| x.kind == e.kind)
            .map(|x| (x.t_s - e.t_s).abs())
            .min()
            .expect("an extremum of the kind");
        assert!(
            near <= 900,
            "{:?} at {} is {near} s from the curve",
            e.kind,
            e.t_s
        );
        worst = worst.max(near);
    }
    println!("Curve vs events worst: {worst} s");
}
