// SPDX-License-Identifier: GPL-3.0-or-later
//! The station library over the two built-in files.

mod common;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use common::unix_s;
use dhruva_core::Bounds;
use dhruva_tides::{
    Event, EventKind, SourceSpec, SourceStatus, StationId, StationInfo, StationKind, TideError,
    TideLibrary, resolve_zone,
};

fn data(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join(rel)
}

fn xtide_spec() -> SourceSpec {
    SourceSpec {
        key: "builtin:xtide".into(),
        name: "XTide".into(),
        path: data("xtide/harmonics-dwf-20251228-free.tcd"),
    }
}

fn ticon_spec(key: &str) -> SourceSpec {
    SourceSpec {
        key: key.into(),
        name: "TICON".into(),
        path: data("ticon/ticon-europe-global.tcd"),
    }
}

fn lib() -> &'static (TideLibrary, Vec<SourceStatus>) {
    static L: OnceLock<(TideLibrary, Vec<SourceStatus>)> = OnceLock::new();
    L.get_or_init(|| TideLibrary::load(&[xtide_spec(), ticon_spec("builtin:ticon")]))
}

fn bx(south: f64, west: f64, north: f64, east: f64) -> Bounds {
    Bounds {
        south,
        west,
        north,
        east,
    }
}

const fn _is_send_sync<T: Send + Sync>() {}
const _: () = _is_send_sync::<TideLibrary>();

const T0: i64 = 1_798_761_600; // 2027-01-01T00:00Z

#[test]
fn loads_both_builtin() {
    let (_, st) = lib();
    assert_eq!(st.len(), 2);
    assert!(st.iter().all(|s| s.error.is_none()), "{st:?}");
    assert_eq!(st[0].stations, 8064);
    assert_eq!(st[1].stations, 1690);
}

#[test]
fn bad_source_listed_others_load() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("garbage.tcd");
    std::fs::write(&bad, b"this is not a tide file at all").unwrap();
    let (_, st) = TideLibrary::load(&[
        SourceSpec {
            key: "user".into(),
            name: "Mine".into(),
            path: bad,
        },
        ticon_spec("builtin:ticon"),
    ]);
    let e = st[0].error.as_deref().expect("error");
    assert!(e.contains("garbage.tcd"), "{e}");
    assert_eq!(st[0].stations, 0);
    assert!(st[1].error.is_none());
    assert_eq!(st[1].stations, 1690);
}

#[test]
fn duplicate_higher_wins() {
    let (l, st) = TideLibrary::load(&[ticon_spec("a"), ticon_spec("b")]);
    assert_eq!(st[0].stations, 1690);
    assert_eq!(st[1].stations, 1690);
    let europe = bx(35.0, -10.0, 60.0, 30.0);
    assert!(l.station(&StationId("b#1".into())).is_none());
    assert!(l.station(&StationId("a#1".into())).is_some());
    let got = l.stations_in(europe, T0, 300);
    assert!(!got.is_empty());
    assert!(got.iter().all(|s| s.info.id.0.starts_with("a#")));
}

#[test]
fn stations_in_bounds_and_max() {
    let (l, _) = lib();
    let sf = bx(37.4, -122.7, 38.0, -122.2);
    let all = l.stations_in(sf, T0, 10_000);
    assert!(
        all.iter()
            .any(|s| s.info.name.starts_with("San Francisco,") && s.info.is_reference),
        "{:?}",
        all.iter().map(|s| &s.info.name).collect::<Vec<_>>()
    );
    for s in &all {
        assert!(sf.contains(s.info.pos));
    }
    let five = l.stations_in(sf, T0, 5);
    assert_eq!(five.len(), 5);
    // Both references and subordinates exist; references come first.
    let first_sub = all.iter().position(|s| !s.info.is_reference).expect("sub");
    assert!(all[first_sub..].iter().all(|s| !s.info.is_reference));
    assert!(five.iter().all(|s| s.info.is_reference));
}

#[test]
fn stations_in_crosses_antimeridian() {
    let (l, _) = lib();
    let got = l.stations_in(bx(-20.0, 170.0, -10.0, -170.0), T0, 10_000);
    let has = |lo: f64, hi: f64| {
        got.iter()
            .any(|s| s.info.pos.lon > lo && s.info.pos.lon < hi)
    };
    assert!(has(-172.0, -171.5), "Apia");
    assert!(has(178.0, 178.8), "Suva");
}

#[test]
fn shallowest_depth_first() {
    let (l, _) = lib();
    // Golden Gate Bridge, 0.88 nmi NE of: three depths at one place.
    let got = l.stations_in(bx(37.82, -122.47, 37.84, -122.45), T0, 1000);
    let at = |id: &str| {
        got.iter()
            .position(|s| s.info.id.0 == format!("builtin:xtide#{id}"))
            .unwrap_or_else(|| {
                panic!(
                    "{id} in {:?}",
                    got.iter().map(|s| &s.info.name).collect::<Vec<_>>()
                )
            })
    };
    // 3644 is 21 ft, 3643 is 54 ft, 3642 is 126 ft.
    assert!(at("3644") < at("3643") && at("3643") < at("3642"));
    assert!(got[at("3644")].info.name.contains("(depth 21 ft)"));
}

#[test]
fn state_of_tide_and_current() {
    let (l, _) = lib();
    let at = unix_s(2027, 1, 1, 3, 13);
    let sf = l.stations_in(bx(37.78, -122.50, 37.82, -122.40), at, 100);
    let s = sf
        .iter()
        .find(|s| s.info.name.starts_with("San Francisco,"))
        .expect("SF");
    assert!(s.level_fraction > 0.9, "{}", s.level_fraction);
    assert_eq!(s.info.kind, StationKind::Tide);

    // Find a flood time at Golden Gate from the station's own events.
    let gg_box = bx(37.82, -122.47, 37.84, -122.45);
    let gg = l
        .stations_in(gg_box, at, 100)
        .into_iter()
        .find(|s| s.info.id.0 == "builtin:xtide#3644")
        .expect("gg");
    let p = l.predict(&gg.info.id, T0, T0 + 86400).expect("predict gg");
    let mf = p
        .events
        .iter()
        .find(|e| e.kind == EventKind::MaxFlood)
        .expect("max flood");
    let now = l
        .stations_in(gg_box, mf.t_s, 100)
        .into_iter()
        .find(|s| s.info.id == gg.info.id)
        .unwrap();
    assert!(now.value > 1.0, "{}", now.value);
    assert_eq!(now.direction_deg, Some(52.0));
    assert!(!now.slack);
}

#[test]
fn predict_window_points_and_events() {
    let (l, _) = lib();
    let sf = l
        .stations_in(bx(37.78, -122.50, 37.82, -122.40), T0, 100)
        .into_iter()
        .find(|s| s.info.name.starts_with("San Francisco,"))
        .unwrap();
    let p = l.predict(&sf.info.id, T0, T0 + 86400).expect("predict");
    assert_eq!(p.points.len(), 145);
    assert_eq!(p.points[0].0, T0);
    assert_eq!(p.points[144].0, T0 + 86400);
    assert!((3..=4).contains(&p.events.len()), "{}", p.events.len());
    assert_eq!(p.utc_offset_s, -28800);
    assert_eq!(p.event_offsets_s.len(), p.events.len());
    assert!(matches!(
        l.predict(&sf.info.id, T0, T0 + 9 * 86400),
        Err(TideError::InvalidInput(_))
    ));
    assert!(matches!(
        l.predict(&sf.info.id, T0, T0),
        Err(TideError::InvalidInput(_))
    ));
    assert!(matches!(
        l.predict(&StationId("nope#1".into()), T0, T0 + 600),
        Err(TideError::NotFound(_))
    ));
}

#[test]
fn station_day_spans_dst_change() {
    let (l, _) = lib();
    let sf = l
        .stations_in(bx(37.78, -122.50, 37.82, -122.40), T0, 100)
        .into_iter()
        .find(|s| s.info.name.starts_with("San Francisco,"))
        .unwrap();
    let len = |y, m, d| {
        let (a, b) = l.station_day(&sf.info.id, y, m, d).unwrap();
        b - a
    };
    assert_eq!(len(2027, 3, 14), 23 * 3600);
    assert_eq!(len(2027, 11, 7), 25 * 3600);
    assert_eq!(len(2027, 6, 1), 24 * 3600);
    let (a, _) = l.station_day(&sf.info.id, 2027, 1, 1).unwrap();
    assert_eq!(a, T0 + 8 * 3600);
    assert!(l.station_day(&sf.info.id, 2027, 2, 30).is_err());
}

#[test]
fn unknown_zone_is_utc() {
    assert!(resolve_zone(":Nowhere/Foo").is_none());
    assert!(resolve_zone(":America/Montreal").is_some());
    assert!(resolve_zone("Europe/Paris").is_some());
}

#[test]
fn cache_bounded() {
    let (l, _) = lib();
    let world = bx(-90.0, -180.0, 90.0, 180.0);
    // Reference stations come first in the listing; take ones that predict.
    let mut ok = 0;
    for info in l
        .list_in(world, 10_000)
        .into_iter()
        .filter(|s| s.is_reference)
    {
        if l.predict(&info.id, T0 + 86400, T0 + 86400 + 3600).is_ok() {
            ok += 1;
            assert!(l.cached_constants() <= 256);
            if ok == 300 {
                break;
            }
        }
    }
    assert_eq!(ok, 300);
    assert_eq!(l.cached_constants(), 256);
}

fn idx_lib(name: &str) -> (TideLibrary, Vec<SourceStatus>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/idx")
        .join(name);
    TideLibrary::load(&[SourceSpec {
        key: "u".into(),
        name: "Mine".into(),
        path,
    }])
}

const WORLD: Bounds = Bounds {
    south: -90.0,
    west: -180.0,
    north: 90.0,
    east: 180.0,
};

#[test]
fn hidden_reference_is_not_listed_but_used() {
    let (l, st) = idx_lib("hidden_ref.IDX");
    assert!(st[0].error.is_none(), "{:?}", st[0].error);
    assert_eq!(st[0].stations, 4, "hidden reference not counted");
    let names = |v: Vec<String>| {
        let mut v = v;
        v.sort();
        v
    };
    let listed = names(l.list_in(WORLD, 100).into_iter().map(|s| s.name).collect());
    assert_eq!(
        listed,
        ["Hidden Ref Sub", "Lost Sub", "Second Sub", "Shown Harbour"]
    );
    let t = unix_s(2027, 6, 1, 0, 0);
    let states = l.stations_in(WORLD, t, 100);
    assert!(states.iter().all(|s| s.info.name != "Unlisted Harbour"));
    assert!(states.iter().any(|s| s.info.name == "Hidden Ref Sub"));
    // Lost Sub has no reference: listed with an error, not an error for the call.
    let lost = states.iter().find(|s| s.info.name == "Lost Sub").unwrap();
    assert!(lost.error.as_deref().unwrap().contains("reference"));
    assert!(lost.value.is_nan());
    // Station record 4 is the hidden one.
    assert!(l.station(&StationId("u#4".into())).is_none());
    let sub = l
        .list_in(WORLD, 100)
        .into_iter()
        .find(|s| s.name == "Hidden Ref Sub")
        .unwrap();
    assert!(!sub.is_reference);
    assert_eq!(sub.reference_name.as_deref(), Some("Unlisted Harbour"));
    let p = l
        .predict(&sub.id, t, t + 86400)
        .expect("subordinate predicts");
    assert_eq!(p.points.len(), 145);
    let lost = l
        .list_in(WORLD, 100)
        .into_iter()
        .find(|s| s.name == "Lost Sub")
        .unwrap();
    assert!(l.predict(&lost.id, t, t + 3600).is_err());
}

#[test]
fn warnings_name_file_and_line() {
    let (l, st) = idx_lib("bad_line.IDX");
    assert!(st[0].error.is_none());
    assert_eq!(st[0].warnings.len(), 1, "{:?}", st[0].warnings);
    assert!(
        st[0].warnings[0].contains("bad_line.IDX, line 3"),
        "{:?}",
        st[0].warnings
    );
    assert_eq!(st[0].stations, 2);
    assert_eq!(l.list_in(WORLD, 10).len(), 2);
}

#[test]
fn station_outside_table_years_comes_back_with_an_error() {
    let (l, _) = idx_lib("hidden_ref.IDX");
    // The fixture's tables cover 2026 to 2028.
    let ok = l.stations_in(WORLD, unix_s(2027, 6, 1, 0, 0), 100);
    assert!(ok.len() >= 2);
    // Lost Sub has no reference, so it has an error at any time.
    assert!(
        ok.iter()
            .filter(|s| s.info.name != "Lost Sub")
            .all(|s| s.error.is_none() && s.value.is_finite())
    );
    let old = l.stations_in(WORLD, unix_s(1950, 6, 1, 0, 0), 100);
    assert_eq!(old.len(), ok.len());
    for s in &old {
        assert!(s.error.is_some(), "{:?}", s.info.name);
        assert!(s.value.is_nan() && s.level_fraction.is_nan());
        assert_eq!(s.direction_deg, None);
        assert!(!s.slack);
    }
    let (b, _) = lib();
    let sf = bx(37.78, -122.50, 37.82, -122.40);
    let old = b.stations_in(sf, unix_s(1500, 1, 1, 0, 0), 100);
    assert!(!old.is_empty());
    assert!(old.iter().all(|s| s.error.is_some() && s.value.is_nan()));
}

#[test]
fn odd_bounds_do_not_hang() {
    let (l, _) = lib();
    let inf = f64::INFINITY;
    assert!(l.list_in(bx(-inf, -inf, inf, inf), 5).is_empty());
    assert!(l.list_in(bx(f64::NAN, 0.0, 10.0, 10.0), 5).is_empty());
    assert!(l.list_in(bx(0.0, 0.0, f64::NAN, 10.0), 5).is_empty());
    let huge = l.list_in(bx(-1e9, -1e9, 1e9, 1e9), 5);
    assert_eq!(huge.len(), 5);
    // East beyond 180 wraps: 170 to 190 is 170 to -170.
    let got = l.list_in(bx(-20.0, 170.0, -10.0, 190.0), 10_000);
    assert!(
        got.iter().any(|s| s.pos.lon > -172.0 && s.pos.lon < -171.5),
        "Apia"
    );
    assert!(
        got.iter().any(|s| s.pos.lon > 178.0 && s.pos.lon < 178.8),
        "Suva"
    );
}

#[test]
fn repeated_key_is_an_error() {
    let (l, st) = TideLibrary::load(&[ticon_spec("k"), ticon_spec("k")]);
    assert!(st[0].error.is_none());
    assert_eq!(st[0].stations, 1690);
    let e = st[1].error.as_deref().expect("error");
    assert!(e.contains("used twice"), "{e}");
    assert_eq!(st[1].stations, 0);
    assert!(l.station(&StationId("k#1".into())).is_some());
}

#[test]
fn extreme_times_are_invalid_input() {
    let (l, _) = lib();
    let id = l.list_in(WORLD, 1).remove(0).id;
    for (a, b) in [
        (i64::MIN, i64::MAX),
        (0, i64::MAX),
        (i64::MIN, 0),
        (i64::MAX, i64::MIN),
    ] {
        assert!(
            matches!(l.predict(&id, a, b), Err(TideError::InvalidInput(_))),
            "{a} {b}"
        );
    }
    // Near the end of i64: a window the right size must not overflow either.
    let r = l.predict(&id, i64::MAX - 3600, i64::MAX);
    assert!(r.is_err());
}

fn sf_tide() -> StationInfo {
    lib()
        .0
        .list_in(bx(37.78, -122.50, 37.82, -122.40), 100)
        .into_iter()
        .find(|s| s.name.starts_with("San Francisco,"))
        .expect("SF")
}

fn turns(id: &StationId, kinds: &[EventKind]) -> Vec<Event> {
    let p = lib().0.predict(id, T0, T0 + 2 * 86400).expect("predict");
    p.events
        .into_iter()
        .filter(|e| kinds.contains(&e.kind))
        .collect()
}

#[test]
fn tide_now_rising_and_falling_lead_to_the_next_high_or_low() {
    let id = sf_tide().id;
    let ev = turns(&id, &[EventKind::High, EventKind::Low]);
    let mut seen = [false; 2];
    for w in ev.windows(2) {
        let at = w[0].t_s + (w[1].t_s - w[0].t_s) / 2;
        let now = lib().0.now(&id, at).expect("now");
        assert_eq!(now.at_s, at);
        assert_eq!(now.info.id, id);
        assert_eq!(now.next, Some(w[1]));
        assert_eq!(now.rising, w[1].kind == EventKind::High);
        assert_eq!(now.next_offset_s, -28800);
        assert_eq!((now.direction_deg, now.slack), (None, false));
        seen[usize::from(now.rising)] = true;
    }
    assert_eq!(seen, [true, true]);
}

#[test]
fn tide_now_just_before_and_at_a_turn() {
    let id = sf_tide().id;
    let ev = turns(&id, &[EventKind::High, EventKind::Low]);
    let before = lib().0.now(&id, ev[1].t_s - 1).unwrap();
    assert_eq!(before.next, Some(ev[1]));
    let at = lib().0.now(&id, ev[1].t_s).unwrap();
    assert_eq!(at.next, Some(ev[2]));
    assert_eq!(at.rising, ev[2].kind == EventKind::High);
}

#[test]
fn current_now_has_direction_slack_and_next_slack() {
    let l = &lib().0;
    let id = StationId("builtin:xtide#3644".into());
    let slacks = turns(&id, &[EventKind::Slack]);
    let flood = turns(&id, &[EventKind::MaxFlood])[0];
    let ebb = turns(&id, &[EventKind::MaxEbb])[0];
    for (peak, dir) in [
        (flood, l.station(&id).unwrap().flood_dir_deg),
        (ebb, l.station(&id).unwrap().ebb_dir_deg),
    ] {
        let now = l.now(&id, peak.t_s).unwrap();
        assert!(!now.slack);
        assert!(dir.is_some());
        assert_eq!(now.direction_deg, dir);
        let next = slacks.iter().find(|e| e.t_s > peak.t_s).copied();
        assert_eq!(now.next, next);
    }
    let at = l.now(&id, slacks[0].t_s).unwrap();
    assert!(at.slack, "{}", at.value);
    assert_eq!(at.next, Some(slacks[1]));
    let before = l.now(&id, slacks[1].t_s - 1).unwrap();
    assert_eq!(before.next, Some(slacks[1]));
}

#[test]
fn now_agrees_with_stations_in() {
    let l = &lib().0;
    let at = unix_s(2027, 1, 1, 3, 13);
    let all = l.stations_in(bx(37.78, -122.50, 37.85, -122.40), at, 1000);
    assert!(all.iter().any(|s| s.info.is_reference));
    assert!(all.iter().any(|s| !s.info.is_reference));
    for s in all.iter().filter(|s| s.error.is_none()) {
        let now = l.now(&s.info.id, at).unwrap();
        assert_eq!(now.info, s.info);
        assert_eq!(now.value, s.value);
        assert_eq!(now.rising, s.rising);
        assert_eq!(now.direction_deg, s.direction_deg);
        assert_eq!(now.slack, s.slack);
    }
}

#[test]
fn now_of_an_unpredictable_station_is_an_error() {
    let l = &lib().0;
    assert!(matches!(
        l.now(&StationId("nope#1".into()), T0),
        Err(TideError::NotFound(_))
    ));
    assert!(matches!(
        l.now(&sf_tide().id, unix_s(1500, 1, 1, 0, 0)),
        Err(TideError::YearOutOfRange { year: 1500 })
    ));
    let (small, _) = idx_lib("hidden_ref.IDX");
    let lost = small
        .list_in(WORLD, 100)
        .into_iter()
        .find(|s| s.name == "Lost Sub")
        .unwrap();
    assert!(matches!(
        small.now(&lost.id, unix_s(2027, 6, 1, 0, 0)),
        Err(TideError::MissingReference { .. })
    ));
}

#[test]
fn now_keeps_the_value_when_the_look_ahead_leaves_the_tables() {
    let (l, _) = idx_lib("hidden_ref.IDX");
    let id = l
        .list_in(WORLD, 100)
        .into_iter()
        .find(|s| s.name == "Shown Harbour")
        .unwrap()
        .id;
    // 20 h before the tables end: 26 h ahead fails, the value does not.
    let at = unix_s(2028, 12, 31, 4, 0);
    assert!(l.predict(&id, at, at + 26 * 3600).is_err());
    let now = l.now(&id, at).expect("value");
    assert!(now.value.is_finite());
    let next = now.next.expect("next inside the tables");
    assert!(next.t_s > at && next.t_s <= at + 13 * 3600);
}

#[test]
fn now_at_extreme_times_is_an_error() {
    let l = &lib().0;
    let subordinate = l
        .list_in(bx(37.0, -123.0, 39.0, -121.0), 1000)
        .into_iter()
        .filter(|s| !s.is_reference);
    let ids: Vec<StationId> = subordinate.map(|s| s.id).chain([sf_tide().id]).collect();
    for id in ids {
        for at in [i64::MIN, i64::MIN + 1, i64::MAX - 1, i64::MAX] {
            assert!(l.now(&id, at).is_err(), "{id:?} {at}");
        }
    }
}
