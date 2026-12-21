// SPDX-License-Identifier: GPL-3.0-or-later
//! The station library over the two built-in files.

mod common;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use common::unix_s;
use dhruva_core::Bounds;
use dhruva_tides::{
    EventKind, SourceSpec, SourceStatus, StationId, StationKind, TideError, TideLibrary,
    resolve_zone,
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
    // Reference stations come first in the listing.
    let refs: Vec<_> = l
        .list_in(world, 10_000)
        .into_iter()
        .filter(|s| s.is_reference)
        .map(|s| s.id)
        .take(300)
        .collect();
    assert_eq!(refs.len(), 300);
    for id in &refs {
        let _ = l.predict(id, T0 + 86400, T0 + 86400 + 3600);
    }
    assert!(l.cached_constants() <= 256);
    assert!(l.cached_constants() > 0);
    let _ = l.station(&refs[0]).expect("lookup");
}
