// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine loads the built-in and user tide files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use dhruva_core::{Bounds, LatLon};
use dhruva_engine::{Engine, EngineConfig, EngineEvent, FixSource, PositionFix, TideSourceInfo};
use tempfile::TempDir;

const WAIT: StdDuration = StdDuration::from_secs(120);

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 20, 12, 0, 0).unwrap()
}

fn config(dir: &Path) -> EngineConfig {
    EngineConfig {
        data_dir: dir.join("data"),
        chart_dirs: vec![],
        clock: Some(Arc::new(now)),
        no_tick_thread: true,
        prepared_cache_bytes: None,
        no_tides: false,
        storage_limited: false,
        plugin_launcher: None,
        plugins_disabled: false,
        plugin_hooks: Default::default(),
        own_gps_portable: false,
        library_dirs: vec![],
        free_bytes_for_tests: None,
        download_http_for_tests: false,
    }
}

fn open(dir: &Path) -> Engine {
    let e = Engine::open(config(dir)).unwrap();
    assert!(e.wait_for_tides(WAIT), "tides did not load");
    e
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../dhruva-tides/tests/fixtures/idx")
}

fn ticon_bytes() -> &'static [u8] {
    dhruva_tides::builtin_files()[1].3
}

fn find<'a>(s: &'a [TideSourceInfo], key: &str) -> &'a TideSourceInfo {
    s.iter().find(|i| i.key == key).unwrap()
}

fn sf_bay() -> Bounds {
    Bounds {
        south: 37.4,
        west: -122.7,
        north: 38.0,
        east: -122.2,
    }
}

fn sf_names(e: &Engine) -> Vec<String> {
    e.tide_stations_in(sf_bay(), now(), 300)
        .into_iter()
        .map(|s| s.info.name)
        .collect()
}

#[test]
fn builtin_sources_load() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let s = e.tide_sources();
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].key, "builtin:xtide");
    assert_eq!(s[1].key, "builtin:ticon");
    assert_eq!(s[0].stations, 8064);
    assert_eq!(s[1].stations, 1690);
    for i in &s {
        assert!(
            i.builtin && i.enabled && !i.loading && i.error.is_none(),
            "{i:?}"
        );
    }
    for (_, _, name, bytes) in dhruva_tides::builtin_files() {
        let f = dir.path().join("data/builtin-tides").join(name);
        assert_eq!(std::fs::read(f).unwrap(), bytes);
    }
}

#[test]
fn damaged_builtin_rewritten() {
    let dir = TempDir::new().unwrap();
    drop(open(dir.path()));
    let f = dir
        .path()
        .join("data/builtin-tides")
        .join(dhruva_tides::builtin_files()[0].2);
    let len = std::fs::metadata(&f).unwrap().len();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&f)
        .unwrap()
        .set_len(len / 2)
        .unwrap();
    let e = open(dir.path());
    assert_eq!(e.tide_sources()[0].stations, 8064);
    assert!(e.tide_sources()[0].error.is_none());
}

#[test]
fn builtin_unwritable_listed_other_loads() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("data")).unwrap();
    std::fs::write(dir.path().join("data/builtin-tides"), b"in the way").unwrap();
    let e = open(dir.path());
    assert!(e.wait_for_first_chart_scan(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 2);
    for i in &s {
        let err = i.error.as_deref().expect("error");
        assert!(err.contains("builtin-tides"), "{err}");
        assert_eq!(i.stations, 0);
    }
    // A user file still loads.
    let f = dir.path().join("my-ticon.tcd");
    std::fs::write(&f, ticon_bytes()).unwrap();
    e.add_tide_files(&[f]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 3);
    assert!(s[0].error.is_none(), "{:?}", s[0]);
    assert_eq!(s[0].stations, 1690);
}

#[test]
fn add_remove_move_persist() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    e.add_tide_files(&[fixtures().join("small.IDX")]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let user = dir.path().join("data/user-tides");
    assert!(user.join("small.IDX").is_file());
    assert!(user.join("small").is_file());
    let s = e.tide_sources();
    assert_eq!(s.len(), 3);
    assert!(!s[0].builtin);
    assert_eq!(s[0].name, "small.IDX");
    assert!(s[0].error.is_none(), "{:?}", s[0]);
    assert!(s[0].stations > 0);
    let small_key = s[0].key.clone();

    let tcd = dir.path().join("my-ticon.tcd");
    std::fs::write(&tcd, ticon_bytes()).unwrap();
    e.add_tide_files(&[tcd]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 4);
    assert_eq!(s[0].key, small_key, "new files go at the bottom");
    let ticon_key = s[1].key.clone();
    assert_eq!(s[1].name, "my-ticon.tcd");

    e.move_tide_source(&ticon_key, true).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert_eq!(e.tide_sources()[0].key, ticon_key);
    drop(e);

    let e = open(dir.path());
    let s = e.tide_sources();
    assert_eq!(s[0].key, ticon_key);
    assert_eq!(s[1].key, small_key);
    assert_eq!(s.len(), 4);

    e.remove_tide_source(&small_key).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert!(!user.join("small.IDX").exists());
    assert!(!user.join("small").exists());
    assert_eq!(e.tide_sources().len(), 3);
    // Built-ins cannot be removed.
    assert!(e.remove_tide_source("builtin:xtide").is_err());
}

#[test]
fn add_same_file_twice_adds_once() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let a = dir.path().join("a.tcd");
    let b = dir.path().join("b.tcd");
    std::fs::write(&a, ticon_bytes()).unwrap();
    std::fs::write(&b, ticon_bytes()).unwrap();
    e.add_tide_files(std::slice::from_ref(&a)).unwrap();
    e.add_tide_files(&[a, b]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert_eq!(e.tide_sources().len(), 3);
    let n = std::fs::read_dir(dir.path().join("data/user-tides"))
        .unwrap()
        .count();
    assert_eq!(n, 1);
}

#[test]
fn quick_changes_are_not_lost() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    e.add_tide_files(&[fixtures().join("small.IDX")]).unwrap();
    e.set_builtin_tides_enabled("builtin:ticon", false).unwrap();
    e.add_tide_files(&[fixtures().join("feet_knots2.IDX")])
        .unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 4);
    assert!(s[0].stations > 0 && s[1].stations > 0);
    assert!(!find(&s, "builtin:ticon").enabled);
    assert_eq!(find(&s, "builtin:ticon").stations, 0);
}

#[test]
fn bad_user_file_listed_by_name() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let bad = dir.path().join("garbage.tcd");
    std::fs::write(&bad, b"this is not a tide file at all").unwrap();
    e.add_tide_files(&[bad]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 3);
    assert_eq!(s[0].name, "garbage.tcd");
    assert!(s[0].error.as_deref().unwrap().contains("garbage.tcd"));
    assert_eq!(find(&s, "builtin:xtide").stations, 8064);
    // The bad file can be removed.
    let key = s[0].key.clone();
    e.remove_tide_source(&key).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert_eq!(e.tide_sources().len(), 2);
}

#[test]
fn builtin_switch_off() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    assert!(sf_names(&e).iter().any(|n| n.starts_with("San Francisco")));
    e.set_builtin_tides_enabled("builtin:xtide", false).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert!(!sf_names(&e).iter().any(|n| n.starts_with("San Francisco")));
    let s = e.tide_sources();
    assert!(!s[0].enabled);
    assert_eq!(s[0].stations, 0);
    assert!(e.set_builtin_tides_enabled("nope", false).is_err());
    drop(e);
    let e = open(dir.path());
    assert!(!e.tide_sources()[0].enabled);
    assert!(!sf_names(&e).iter().any(|n| n.starts_with("San Francisco")));
    e.set_builtin_tides_enabled("builtin:xtide", true).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert!(sf_names(&e).iter().any(|n| n.starts_with("San Francisco")));
}

#[test]
fn bad_stored_settings_fall_back() {
    let dir = TempDir::new().unwrap();
    drop(open(dir.path()));
    let st = dhruva_engine::Store::open(&dir.path().join("data/dhruva.sqlite")).unwrap();
    st.set_setting("tide_files", "not json").unwrap();
    st.set_setting("tides_builtin_off", "{{").unwrap();
    drop(st);
    let e = open(dir.path());
    let s = e.tide_sources();
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|i| i.enabled && i.error.is_none()));
}

#[test]
fn queries_before_load_are_empty() {
    let dir = TempDir::new().unwrap();
    let e = Engine::open(config(dir.path())).unwrap();
    // The load may or may not be done; either way no panic, and the
    // sources are listed.
    let _ = e.tide_stations_in(sf_bay(), now(), 10);
    assert_eq!(e.tide_sources().len(), 2);
    assert!(e.wait_for_tides(WAIT));
}

fn fix_at(pos: LatLon) -> PositionFix {
    PositionFix {
        pos,
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: now(),
        source: FixSource::Device,
    }
}

#[test]
fn prediction_with_distance() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let sf = e
        .tide_stations_in(sf_bay(), now(), 300)
        .into_iter()
        .find(|s| s.info.name.starts_with("San Francisco,"))
        .expect("San Francisco");
    let id = sf.info.id.0.clone();
    let to = now() + Duration::hours(24);

    let (p, d) = e.tide_prediction(&id, now(), to).unwrap();
    assert!(d.is_none(), "no fix, no distance");
    assert!(!p.points.is_empty());

    e.push_fix(fix_at(LatLon {
        lat: 37.8292,
        lon: -122.4620,
    }));
    let (_, d) = e.tide_prediction(&id, now(), to).unwrap();
    let (nm, deg) = d.expect("distance");
    assert!(nm > 0.0 && nm < 5.0, "{nm}");
    assert!((0.0..360.0).contains(&deg), "{deg}");

    assert!(
        e.tide_prediction("builtin:xtide#99999999", now(), to)
            .is_err()
    );
    let day = e
        .tide_station_day(&id, NaiveDate::from_ymd_opt(2026, 12, 20).unwrap())
        .unwrap();
    assert!(day.1 - day.0 == Duration::hours(24));
    // A year outside the tables.
    let far = Utc.with_ymd_and_hms(2200, 1, 1, 0, 0, 0).unwrap();
    let err = e.tide_prediction(&id, far, far + Duration::hours(24));
    assert_eq!(
        err.unwrap_err().to_string(),
        "No prediction for 2200 in this data"
    );
}

fn wait_event(rx: &Receiver<EngineEvent>) -> bool {
    while let Ok(ev) = rx.recv_timeout(WAIT) {
        if ev == EngineEvent::TidesChanged {
            return true;
        }
    }
    false
}

#[test]
fn tides_changed_event_sent() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let rx = e.subscribe();
    e.add_tide_files(&[fixtures().join("small.IDX")]).unwrap();
    assert!(wait_event(&rx));
    assert!(e.wait_for_tides(WAIT));
    assert_eq!(e.tide_sources().len(), 3);
}

#[test]
fn idx_and_harmonic_from_different_folders_in_one_pick() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::copy(fixtures().join("small.IDX"), a.join("small.IDX")).unwrap();
    std::fs::copy(fixtures().join("small"), b.join("small")).unwrap();
    e.add_tide_files(&[a.join("small.IDX"), b.join("small")])
        .unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 3, "{s:?}");
    assert!(s[0].error.is_none(), "{:?}", s[0]);
    assert!(s[0].stations > 0);
}

#[test]
fn harmonic_added_after_idx_completes_it_and_remove_cleans_up() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let user = dir.path().join("data/user-tides");
    // The IDX alone: copied to a folder with no HARMONIC file beside it.
    let alone = dir.path().join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    std::fs::copy(fixtures().join("small.IDX"), alone.join("small.IDX")).unwrap();
    e.add_tide_files(&[alone.join("small.IDX")]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let err = e.tide_sources()[0].error.clone().expect("no HARMONIC yet");
    assert!(err.contains("HARMONIC file not found"), "{err}");
    e.add_tide_files(&[fixtures().join("small")]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 3, "the HARMONIC file is not a source: {s:?}");
    assert!(s[0].error.is_none(), "{:?}", s[0]);
    assert!(s[0].stations > 0);
    let key = s[0].key.clone();
    e.remove_tide_source(&key).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert!(!user.join("small.IDX").exists());
    assert!(!user.join("small").exists());
}

#[test]
fn remove_keeps_a_file_another_source_uses() {
    let dir = TempDir::new().unwrap();
    drop(open(dir.path()));
    let user = dir.path().join("data/user-tides");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::copy(fixtures().join("small.IDX"), user.join("small.IDX")).unwrap();
    std::fs::copy(fixtures().join("small"), user.join("small")).unwrap();
    let st = dhruva_engine::Store::open(&dir.path().join("data/dhruva.sqlite")).unwrap();
    st.set_setting("tide_files", r#"["small.IDX","small"]"#)
        .unwrap();
    drop(st);
    let e = open(dir.path());
    e.remove_tide_source("small.IDX").unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert!(!user.join("small.IDX").exists());
    assert!(user.join("small").exists(), "still listed as a source");
}

#[test]
fn remove_leaves_the_original_and_same_names_are_both_kept() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let one = a.join("same.tcd");
    let two = b.join("same.tcd");
    std::fs::write(&one, ticon_bytes()).unwrap();
    // A different file with the same name: one more byte at the end.
    let mut more = ticon_bytes().to_vec();
    more.push(0);
    std::fs::write(&two, &more).unwrap();
    e.add_tide_files(std::slice::from_ref(&one)).unwrap();
    e.add_tide_files(std::slice::from_ref(&two)).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 4);
    let user = dir.path().join("data/user-tides");
    assert!(user.join("same.tcd").is_file());
    assert!(user.join("same-1.tcd").is_file());
    assert!(s[0].error.is_none() && s[1].error.is_none(), "{s:?}");
    assert_ne!(s[0].key, s[1].key);
    let key = s[0].key.clone();
    e.remove_tide_source(&key).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert!(one.is_file() && two.is_file(), "originals stay");
}

#[test]
fn keys_do_not_hold_the_data_folder() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    e.add_tide_files(&[fixtures().join("small.IDX")]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert_eq!(e.tide_sources()[0].key, "small.IDX");
    drop(e);
    // Move the data folder: the source still loads.
    let moved = dir.path().join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    std::fs::rename(dir.path().join("data"), moved.join("data")).unwrap();
    let e = open(&moved);
    assert!(
        e.tide_sources()[0].error.is_none(),
        "{:?}",
        e.tide_sources()[0]
    );
}

#[test]
fn dropped_engine_does_not_recreate_the_data_folder() {
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    drop(Engine::open(config(dir.path())).unwrap());
    // A write still in flight can make the first tries fail; try again.
    for _ in 0..1000 {
        if std::fs::remove_dir_all(&data).is_ok() || !data.exists() {
            break;
        }
        std::thread::yield_now();
    }
    assert!(!data.exists(), "could not remove data");
    // The load thread may still be running; it must not write its folders
    // again (the chart scan makes its own, so only these are checked).
    for _ in 0..1000 {
        assert!(!data.join("builtin-tides").exists(), "recreated");
        assert!(!data.join("user-tides").exists(), "recreated");
        std::thread::yield_now();
    }
}

#[test]
fn picking_the_pair_again_fixes_a_broken_idx() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let alone = dir.path().join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    std::fs::copy(fixtures().join("small.IDX"), alone.join("small.IDX")).unwrap();
    e.add_tide_files(&[alone.join("small.IDX")]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert!(e.tide_sources()[0].error.is_some());
    e.add_tide_files(&[alone.join("small.IDX"), fixtures().join("small")])
        .unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 3, "{s:?}");
    assert!(s[0].error.is_none(), "{:?}", s[0]);
    assert!(s[0].stations > 0);
}

#[test]
fn pairing_prefers_the_idx_own_folder() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    // Two different pairs, both named x.IDX and x.
    std::fs::copy(fixtures().join("small.IDX"), a.join("x.IDX")).unwrap();
    std::fs::copy(fixtures().join("small"), a.join("x")).unwrap();
    std::fs::copy(fixtures().join("feet_knots2.IDX"), b.join("x.IDX")).unwrap();
    std::fs::copy(fixtures().join("feet_knots2"), b.join("x")).unwrap();
    // The first pair is picked after the second, so order cannot decide.
    e.add_tide_files(&[b.join("x"), a.join("x.IDX"), a.join("x"), b.join("x.IDX")])
        .unwrap();
    assert!(e.wait_for_tides(WAIT));
    let s = e.tide_sources();
    assert_eq!(s.len(), 4, "{s:?}");
    assert!(s[0].error.is_none() && s[1].error.is_none(), "{s:?}");
    let user = dir.path().join("data/user-tides");
    let same =
        |n: &str, from: &Path| std::fs::read(user.join(n)).unwrap() == std::fs::read(from).unwrap();
    assert!(same("x.IDX", &a.join("x.IDX")) && same("x", &a.join("x")));
    assert!(same("x-1.IDX", &b.join("x.IDX")) && same("x-1", &b.join("x")));
}

#[test]
fn a_different_harmonic_file_replaces_the_copy() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    e.add_tide_files(&[fixtures().join("small.IDX")]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let copy = dir.path().join("data/user-tides/small");
    let mut other = std::fs::read(fixtures().join("small")).unwrap();
    other.extend_from_slice(b"\n# changed\n");
    let picked = dir.path().join("other/small");
    std::fs::create_dir_all(picked.parent().unwrap()).unwrap();
    std::fs::write(&picked, &other).unwrap();
    e.add_tide_files(std::slice::from_ref(&picked)).unwrap();
    assert!(e.wait_for_tides(WAIT));
    assert_eq!(std::fs::read(&copy).unwrap(), other);
    assert_eq!(e.tide_sources().len(), 3);
}

fn user_files(dir: &Path) -> usize {
    std::fs::read_dir(dir.join("data/user-tides")).map_or(0, |d| d.count())
}

fn big_file(path: &Path, head: &[u8]) {
    use std::io::Write;
    let mut f = std::fs::File::create(path).unwrap();
    f.write_all(head).unwrap();
    f.set_len(dhruva_tides::MAX_TIDE_FILE_BYTES + 1).unwrap();
}

#[test]
fn a_file_over_the_cap_is_refused_by_name_and_not_copied() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    // A TCD-looking file, an IDX and a HARMONIC file, each too big.
    let tcd = dir.path().join("huge.tcd");
    big_file(&tcd, b"[VERSION] = 1\n");
    let err = e.add_tide_files(&[tcd]).unwrap_err().to_string();
    assert!(
        err.contains("huge.tcd") && err.contains("too large"),
        "{err}"
    );

    let idx = dir.path().join("big.IDX");
    big_file(&idx, b"# x\n");
    let err = e.add_tide_files(&[idx]).unwrap_err().to_string();
    assert!(
        err.contains("big.IDX") && err.contains("too large"),
        "{err}"
    );

    // A small IDX with a huge HARMONIC file picked with it.
    let small = dir.path().join("small.IDX");
    std::fs::write(&small, b"# x\n").unwrap();
    let h = dir.path().join("small");
    big_file(&h, b"x");
    let err = e.add_tide_files(&[small, h]).unwrap_err().to_string();
    assert!(err.contains("small") && err.contains("too large"), "{err}");

    assert_eq!(user_files(dir.path()), 0, "nothing was copied");
    assert_eq!(e.tide_sources().len(), 2);
}

#[test]
fn a_huge_harmonic_cannot_replace_a_listed_one() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    e.add_tide_files(&[fixtures().join("small.IDX")]).unwrap();
    assert!(e.wait_for_tides(WAIT));
    let before = user_files(dir.path());
    let h = dir.path().join("small");
    big_file(&h, b"x");
    let err = e.add_tide_files(&[h]).unwrap_err().to_string();
    assert!(err.contains("too large"), "{err}");
    assert_eq!(user_files(dir.path()), before);
}

#[test]
fn no_tides_starts_no_load_and_sends_no_event() {
    let dir = TempDir::new().unwrap();
    let e = Engine::open(EngineConfig {
        no_tides: true,
        storage_limited: false,
        plugin_launcher: None,
        plugins_disabled: false,
        plugin_hooks: Default::default(),
        own_gps_portable: false,
        library_dirs: vec![],
        ..config(dir.path())
    })
    .unwrap();
    let rx = e.subscribe();
    assert!(e.tide_sources().is_empty());
    assert!(e.wait_for_tides(StdDuration::from_millis(50)));
    assert!(e.tide_stations_in(sf_bay(), now(), 300).is_empty());
    // Nothing is written either, and a later change does not start a load.
    assert!(!dir.path().join("data/builtin-tides").exists());
    e.add_tide_files(&[fixtures().join("small.IDX")]).unwrap();
    assert!(!wait_event_for(&rx, StdDuration::from_secs(2)));
    assert!(e.tide_sources().is_empty());
}

fn wait_event_for(rx: &Receiver<EngineEvent>, t: StdDuration) -> bool {
    let end = std::time::Instant::now() + t;
    while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(EngineEvent::TidesChanged) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

#[test]
fn tide_now_with_distance() {
    let dir = TempDir::new().unwrap();
    let e = open(dir.path());
    let sf = e
        .tide_stations_in(sf_bay(), now(), 300)
        .into_iter()
        .find(|s| s.info.name.starts_with("San Francisco,"))
        .expect("San Francisco");
    let id = sf.info.id.0.clone();

    let (t, d) = e.tide_now(&id, now()).unwrap();
    assert!(d.is_none(), "no fix, no distance");
    assert_eq!((t.value, t.rising), (sf.value, sf.rising));
    assert!(t.next.expect("next").t_s > now().timestamp());

    e.push_fix(fix_at(LatLon {
        lat: 37.8292,
        lon: -122.4620,
    }));
    let (_, d) = e.tide_now(&id, now()).unwrap();
    let (_, same) = e
        .tide_prediction(&id, now(), now() + Duration::hours(24))
        .unwrap();
    assert!(d.is_some());
    assert_eq!(d, same);

    assert!(matches!(
        e.tide_now("builtin:xtide#99999999", now()),
        Err(dhruva_engine::EngineError::NotFound)
    ));
    let far = Utc.with_ymd_and_hms(2200, 1, 1, 0, 0, 0).unwrap();
    assert_eq!(
        e.tide_now(&id, far).unwrap_err().to_string(),
        "No prediction for 2200 in this data"
    );
}

#[test]
fn an_old_position_gives_no_distance() {
    let dir = TempDir::new().unwrap();
    let t = Arc::new(std::sync::Mutex::new(now()));
    let mut cfg = config(dir.path());
    let c = t.clone();
    cfg.clock = Some(Arc::new(move || *c.lock().unwrap()));
    let e = Engine::open(cfg).unwrap();
    assert!(e.wait_for_tides(WAIT), "tides did not load");
    let id = e.tide_stations_in(sf_bay(), now(), 1)[0].info.id.0.clone();
    let to = now() + Duration::hours(24);
    e.push_fix(fix_at(LatLon {
        lat: 37.8292,
        lon: -122.4620,
    }));
    *t.lock().unwrap() += Duration::seconds(14);
    assert!(e.tide_prediction(&id, now(), to).unwrap().1.is_some());
    assert!(e.tide_now(&id, now()).unwrap().1.is_some());
    *t.lock().unwrap() += Duration::seconds(1);
    assert!(e.tide_prediction(&id, now(), to).unwrap().1.is_none());
    assert!(e.tide_now(&id, now()).unwrap().1.is_none());
}
