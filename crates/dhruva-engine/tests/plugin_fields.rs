// SPDX-License-Identifier: GPL-3.0-or-later
//! The field store and the `fields` services (weather plan, Task B1): the
//! store's rules and budget, the services over the protocol (permission,
//! parts, stamped publisher) and the whole chain with a real guest.

mod common;
#[path = "support/fake_host.rs"]
mod fake_host;
#[path = "support/layers_rig.rs"]
mod rig;

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::FakeClock;
use dhruva_engine::plugins::fields::{Budget, FieldNoticeKind, FieldStore};
use dhruva_engine::plugins::{PluginCode, PluginHooks, PluginState, PluginTime};
use dhruva_engine::{Engine, HostKind, InstallSource, InstalledPlugin, PluginStore};
use dhruva_plugin_protocol::*;
use fake_host::{FakeHost, FakeLauncher};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(60);
const HOUR: i64 = 3_600_000;

const A: &str = "org.a";
const B: &str = "org.b";
const C: &str = "org.c";

fn wait_until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

// ---------------------------------------------------------------- data

fn bbox(south: f64, west: f64, north: f64, east: f64) -> Bbox {
    Bbox {
        south_deg: south,
        west_deg: west,
        north_deg: north,
        east_deg: east,
    }
}

fn meta(dataset: &str, q: FieldQuantity, part: u8, steps: usize) -> FieldMeta {
    FieldMeta {
        dataset: dataset.into(),
        quantity: q,
        level: FieldLevel::Surface,
        part,
        run_time_ms: 5 * HOUR,
        valid_times_ms: (0..steps as i64).map(|i| i * HOUR).collect(),
        source: "test model".into(),
    }
}

/// A grid whose value at (comp, row, col) is `f(comp, row, col)`.
fn grid(
    area: Bbox,
    cols: u32,
    rows: u32,
    comps: usize,
    f: impl Fn(usize, usize, usize) -> f32,
) -> Grid {
    let mut values = Vec::new();
    for c in 0..comps {
        for r in 0..rows as usize {
            for k in 0..cols as usize {
                values.push(f(c, r, k));
            }
        }
    }
    Grid {
        area,
        columns: cols,
        rows,
        values,
    }
}

fn store_with(dir: &Path, disk: u64, ram: u64) -> FieldStore {
    FieldStore::new(
        dir.join("field-cache"),
        Budget {
            disk_bytes: disk,
            ram_bytes: ram,
        },
    )
}

fn store() -> (TempDir, FieldStore) {
    let d = TempDir::new().unwrap();
    let s = FieldStore::new(d.path().join("field-cache"), Budget::platform());
    (d, s)
}

/// A 100 x 100 scalar field of one step: 40,000 bytes.
fn small(s: &FieldStore, plugin: &str, dataset: &str) -> Result<String, HostError> {
    let area = bbox(0.0, 0.0, 10.0, 10.0);
    s.publish(
        plugin,
        meta(dataset, FieldQuantity::PressureMslPa, 0, 1),
        vec![grid(area, 100, 100, 1, |_, r, c| (r + c) as f32)],
    )
}

fn near(a: f32, b: f32, tol: f32) {
    assert!((a - b).abs() <= tol, "{a} is not within {tol} of {b}");
}

// ---------------------------------------------------------------- the store

#[test]
fn bad_grid_refused_with_reason() {
    let (_d, s) = store();
    let area = bbox(0.0, 0.0, 10.0, 10.0);
    let ok = || grid(area, 3, 3, 1, |_, _, _| 1.0);
    let m = |steps| meta("ds", FieldQuantity::PressureMslPa, 0, steps);
    let invalid = |r: Result<String, HostError>| match r {
        Err(HostError::InvalidInput(t)) => t,
        other => panic!("expected invalid-input, got {other:?}"),
    };
    // A size mismatch.
    let mut g = ok();
    g.values.pop();
    let t = invalid(s.publish(A, m(1), vec![g]));
    assert!(t.contains("values"), "{t}");
    // A vector field needs two planes.
    let t = invalid(s.publish(A, meta("ds", FieldQuantity::WindMps, 0, 1), vec![ok()]));
    assert!(t.contains("values"), "{t}");
    // NaN bounds.
    let mut g = ok();
    g.area.north_deg = f64::NAN;
    let t = invalid(s.publish(A, m(1), vec![g]));
    assert!(t.contains("number"), "{t}");
    // Longitude 200.
    let mut g = ok();
    g.area.east_deg = 200.0;
    let t = invalid(s.publish(A, m(1), vec![g]));
    assert!(t.contains("outside the globe"), "{t}");
    // Times going backwards.
    let mut meta_back = m(2);
    meta_back.valid_times_ms = vec![HOUR, 0];
    let t = invalid(s.publish(A, meta_back, vec![ok(), ok()]));
    assert!(t.contains("ascending"), "{t}");
    // A duplicate time.
    let mut meta_dup = m(2);
    meta_dup.valid_times_ms = vec![HOUR, HOUR];
    invalid(s.publish(A, meta_dup, vec![ok(), ok()]));
    // 242 steps: over the limit.
    let r = s.publish(A, m(242), (0..242).map(|_| ok()).collect());
    assert_eq!(r, Err(HostError::TooLarge));
    // 241 is fine.
    s.publish(A, m(241), (0..241).map(|_| ok()).collect())
        .expect("241 steps");
    // The same identity twice.
    let t = invalid(s.publish(A, m(241), (0..241).map(|_| ok()).collect()));
    assert!(t.contains("replace"), "{t}");
    // Other bad shapes.
    let mut g = ok();
    g.columns = 1;
    g.values.truncate(3);
    invalid(s.publish(A, m(1), vec![g]));
    invalid(s.publish(A, m(1), vec![]));
    // Grids that differ from each other.
    let other = grid(area, 4, 3, 1, |_, _, _| 1.0);
    invalid(s.publish(
        A,
        meta("d2", FieldQuantity::PressureMslPa, 0, 2),
        vec![ok(), other],
    ));
    // Only the one good field was kept.
    assert_eq!(s.field_count(), 1);
    assert_eq!(s.pending_uploads(), 0);
}

#[test]
fn a_plugin_has_at_most_64_fields() {
    let (_d, s) = store();
    for i in 0..64 {
        small(&s, A, &format!("ds{i}")).expect("under the limit");
    }
    assert_eq!(small(&s, A, "one-more"), Err(HostError::TooLarge));
    // Another plugin is not held to it.
    small(&s, B, "mine").expect("B's own count");
}

#[test]
fn replace_keeps_the_id_and_checks_identity() {
    let (_d, s) = store();
    let area = bbox(0.0, 0.0, 10.0, 10.0);
    let id = s
        .publish(
            A,
            meta("ds", FieldQuantity::PressureMslPa, 0, 1),
            vec![grid(area, 3, 3, 1, |_, _, _| 1.0)],
        )
        .unwrap();
    let mut m = meta("ds", FieldQuantity::PressureMslPa, 0, 1);
    m.run_time_ms = 99;
    m.source = "new run".into();
    s.replace(A, &id, m, vec![grid(area, 3, 3, 1, |_, _, _| 7.0)])
        .unwrap();
    let list = s.list(A, false);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, id);
    assert_eq!(list[0].meta.run_time_ms, 99);
    let v = s
        .sample(std::slice::from_ref(&id), &[(5.0, 5.0)], 0)
        .unwrap();
    near(v[0][0], 7.0, 1e-6);
    // Another dataset is another identity.
    let r = s.replace(
        A,
        &id,
        meta("other", FieldQuantity::PressureMslPa, 0, 1),
        vec![grid(area, 3, 3, 1, |_, _, _| 1.0)],
    );
    assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
    // And it is only the owner's to replace.
    let r = s.replace(
        B,
        &id,
        meta("ds", FieldQuantity::PressureMslPa, 0, 1),
        vec![grid(area, 3, 3, 1, |_, _, _| 1.0)],
    );
    assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
    assert_eq!(s.disk_used(), 9 * 4);
}

#[test]
fn sample_between_steps_is_linear() {
    let (_d, s) = store();
    let area = bbox(0.0, 0.0, 10.0, 10.0);
    // Pressure: step 0 is the column number, step 1 that plus 100.
    let id = s
        .publish(
            A,
            meta("p", FieldQuantity::PressureMslPa, 0, 2),
            vec![
                grid(area, 3, 3, 1, |_, _, c| c as f32),
                grid(area, 3, 3, 1, |_, _, c| c as f32 + 100.0),
            ],
        )
        .unwrap();
    let at = |lat: f64, lon: f64, t: i64| {
        s.sample(std::slice::from_ref(&id), &[(lat, lon)], t)
            .unwrap()[0][0]
    };
    // At the steps.
    near(at(5.0, 5.0, 0), 1.0, 1e-5);
    near(at(5.0, 5.0, HOUR), 101.0, 1e-5);
    // Halfway in time, a quarter in time.
    near(at(5.0, 5.0, HOUR / 2), 51.0, 1e-4);
    near(at(5.0, 5.0, HOUR / 4), 26.0, 1e-4);
    // Bilinear in space: the column at lon 2.5 is 0.5.
    near(at(7.0, 2.5, 0), 0.5, 1e-5);
    near(at(7.0, 2.5, HOUR / 2), 50.5, 1e-4);
    // A wind: u and v interpolate separately, u first then v for each point.
    let w = s
        .publish(
            A,
            meta("w", FieldQuantity::WindMps, 0, 2),
            vec![
                grid(area, 3, 3, 2, |c, _, _| if c == 0 { 2.0 } else { -1.0 }),
                grid(area, 3, 3, 2, |c, _, _| if c == 0 { 4.0 } else { -3.0 }),
            ],
        )
        .unwrap();
    let v = s.sample(&[w], &[(5.0, 5.0), (1.0, 1.0)], HOUR / 4).unwrap();
    assert_eq!(v[0].len(), 4);
    near(v[0][0], 2.5, 1e-5);
    near(v[0][1], -1.5, 1e-5);
    near(v[0][2], 2.5, 1e-5);
    near(v[0][3], -1.5, 1e-5);
}

#[test]
fn sample_wave_direction_wraps_through_north() {
    let (_d, s) = store();
    let area = bbox(0.0, 0.0, 10.0, 10.0);
    // Left column 350 degrees, right column 10: halfway is north, not south.
    let id = s
        .publish(
            A,
            meta("wv", FieldQuantity::WaveDirMeanFromDeg, 0, 2),
            vec![
                grid(area, 2, 2, 1, |_, _, c| if c == 0 { 350.0 } else { 10.0 }),
                grid(area, 2, 2, 1, |_, _, c| if c == 0 { 10.0 } else { 350.0 }),
            ],
        )
        .unwrap();
    let at = |lon: f64, t: i64| {
        s.sample(std::slice::from_ref(&id), &[(5.0, lon)], t)
            .unwrap()[0][0]
    };
    let wrapped = |d: f32| (d.rem_euclid(360.0)).min(360.0 - d.rem_euclid(360.0));
    assert!(wrapped(at(5.0, 0)) < 0.01, "{}", at(5.0, 0));
    // A quarter of the way east from 350 to 10 is about 355 (angles blend
    // as directions, not as plain numbers).
    near(at(2.5, 0), 355.0, 0.1);
    // In time: the same two angles from one step to the next.
    assert!(wrapped(at(0.0, HOUR / 2)) < 0.01, "{}", at(0.0, HOUR / 2));
    // The answer is always 0 to 360.
    for lon in [0.0, 1.0, 5.0, 9.0, 10.0] {
        let d = at(lon, 0);
        assert!((0.0..360.0).contains(&d), "{d}");
    }
}

#[test]
fn sample_outside_range_is_nan() {
    let (_d, s) = store();
    let area = bbox(10.0, 20.0, 20.0, 30.0);
    let id = s
        .publish(
            A,
            meta("p", FieldQuantity::PressureMslPa, 0, 2),
            vec![
                grid(area, 3, 3, 1, |_, _, _| 5.0),
                grid(area, 3, 3, 1, |_, _, _| 5.0),
            ],
        )
        .unwrap();
    let at = |lat: f64, lon: f64, t: i64| {
        s.sample(std::slice::from_ref(&id), &[(lat, lon)], t)
            .unwrap()[0][0]
    };
    near(at(15.0, 25.0, 0), 5.0, 1e-6);
    near(at(15.0, 25.0, HOUR), 5.0, 1e-6);
    // The edges of the area are inside.
    near(at(10.0, 20.0, 0), 5.0, 1e-6);
    near(at(20.0, 30.0, 0), 5.0, 1e-6);
    // Outside in space.
    assert!(at(9.99, 25.0, 0).is_nan());
    assert!(at(20.01, 25.0, 0).is_nan());
    assert!(at(15.0, 19.99, 0).is_nan());
    assert!(at(15.0, 30.01, 0).is_nan());
    // Outside in time.
    assert!(at(15.0, 25.0, -1).is_nan());
    assert!(at(15.0, 25.0, HOUR + 1).is_nan());
    // NaN inside the data is "no data" and spreads to what it touches.
    let hole = s
        .publish(
            A,
            meta("hole", FieldQuantity::PressureMslPa, 0, 1),
            vec![grid(area, 3, 3, 1, |_, r, c| {
                if r == 1 && c == 1 { f32::NAN } else { 1.0 }
            })],
        )
        .unwrap();
    let v = s.sample(&[hole], &[(15.0, 25.0), (10.0, 20.0)], 0).unwrap();
    assert!(v[0][0].is_nan());
    near(v[0][1], 1.0, 1e-6);
    // Bad points and too many are refused.
    assert!(
        s.sample(std::slice::from_ref(&id), &[(f64::NAN, 0.0)], 0)
            .is_err()
    );
    assert!(
        s.sample(std::slice::from_ref(&id), &[(0.0, 181.0)], 0)
            .is_err()
    );
    let many = vec![(15.0, 25.0); 10_001];
    assert_eq!(
        s.sample(std::slice::from_ref(&id), &many, 0),
        Err(HostError::TooLarge)
    );
    let ids = vec![id.clone(); 17];
    assert_eq!(s.sample(&ids, &[(15.0, 25.0)], 0), Err(HostError::TooLarge));
}

#[test]
fn parts_joined_at_antimeridian() {
    let (_d, s) = store();
    // A field of "longitude plus a turn for the east": continuous across 180.
    let west = bbox(0.0, 170.0, 10.0, 180.0);
    let east = bbox(0.0, -180.0, 10.0, -170.0);
    let value = |a: &Bbox, cols: u32, k: usize| {
        let lon = a.west_deg + (a.east_deg - a.west_deg) * k as f64 / f64::from(cols - 1);
        (if lon < 0.0 { lon + 360.0 } else { lon }) as f32
    };
    let p0 = s
        .publish(
            A,
            meta("g", FieldQuantity::PressureMslPa, 0, 1),
            vec![grid(west, 11, 3, 1, |_, _, k| value(&west, 11, k))],
        )
        .unwrap();
    let mut m1 = meta("g", FieldQuantity::PressureMslPa, 1, 1);
    m1.level = FieldLevel::Surface;
    let p1 = s
        .publish(
            A,
            m1,
            vec![grid(east, 11, 3, 1, |_, _, k| value(&east, 11, k))],
        )
        .unwrap();
    let pts = [
        (5.0, 175.0),
        (5.0, 179.5),
        (5.0, 180.0),
        (5.0, -180.0),
        (5.0, -179.5),
        (5.0, -175.0),
        (5.0, 100.0), // outside both
    ];
    let a = s.sample(std::slice::from_ref(&p0), &pts, 0).unwrap();
    let b = s.sample(std::slice::from_ref(&p1), &pts, 0).unwrap();
    // Either part's id gives the same answer.
    for (x, y) in a[0].iter().zip(&b[0]) {
        assert!(x == y || (x.is_nan() && y.is_nan()), "{x} vs {y}");
    }
    near(a[0][0], 175.0, 1e-3);
    near(a[0][1], 179.5, 1e-3);
    // A point at 180 and one at -180 are the same place.
    near(a[0][2], 180.0, 1e-3);
    near(a[0][3], 180.0, 1e-3);
    near(a[0][4], 180.5, 1e-3);
    near(a[0][5], 185.0, 1e-3);
    assert!(a[0][6].is_nan());
    // The two halves list as two fields; a plugin may remove either.
    assert_eq!(s.list(A, false).len(), 2);
}

#[test]
fn read_grid_cuts_to_the_area_with_one_point_of_margin() {
    let (_d, s) = store();
    let area = bbox(0.0, 0.0, 10.0, 10.0);
    // 11 x 11 points, one degree apart; value = row * 100 + col, and times
    // at 0, 1 h, 2 h, 3 h.
    let id = s
        .publish(
            A,
            meta("p", FieldQuantity::PressureMslPa, 0, 4),
            (0..4)
                .map(|t| {
                    grid(area, 11, 11, 1, move |_, r, c| {
                        (t * 10_000 + r * 100 + c) as f32
                    })
                })
                .collect(),
        )
        .unwrap();
    // Area lon 3 to 5, lat 4 to 6: points 3..5 in x, one more each side.
    let set = s
        .read_grid(&id, bbox(4.0, 3.0, 6.0, 5.0), HOUR, HOUR + 1)
        .unwrap();
    // Steps: the one at or before 1 h (1 h) and at or after 1 h + 1 ms (2 h).
    assert_eq!(set.valid_times_ms, vec![HOUR, 2 * HOUR]);
    assert_eq!(set.run_time_ms, 5 * HOUR);
    let g = &set.grids[0];
    assert_eq!((g.columns, g.rows), (5, 5));
    assert_eq!(
        (
            g.area.west_deg,
            g.area.east_deg,
            g.area.north_deg,
            g.area.south_deg
        ),
        (2.0, 6.0, 7.0, 3.0)
    );
    // Row 0 of the cut is lat 7 = source row 3; col 0 is lon 2.
    assert_eq!(g.values[0], (10_000 + 3 * 100 + 2) as f32);
    assert_eq!(g.values[g.values.len() - 1], (10_000 + 7 * 100 + 6) as f32);
    // A tiny area is never smaller than 2 x 2, and at a corner too.
    let tiny = s.read_grid(&id, bbox(5.0, 5.0, 5.0, 5.5), 0, 0).unwrap();
    assert!(tiny.grids[0].columns >= 2 && tiny.grids[0].rows >= 2);
    let corner = s
        .read_grid(&id, bbox(10.0, 10.0, 10.0, 10.5), 0, 0)
        .unwrap();
    assert_eq!((corner.grids[0].columns, corner.grids[0].rows), (2, 2));
    // Bad areas and times.
    assert!(s.read_grid(&id, bbox(0.0, 5.0, 1.0, 5.0), 0, 0).is_err());
    assert!(s.read_grid(&id, bbox(0.0, 0.0, 1.0, 1.0), 5, 4).is_err());
    assert!(s.read_grid(&id, bbox(0.0, 50.0, 1.0, 60.0), 0, 0).is_err());
}

#[test]
fn read_grid_reply_in_parts_equals_store() {
    let (_d, s) = store();
    let area = bbox(0.0, 0.0, 30.0, 40.0);
    // 300 x 250 points, a vector field, 3 steps: 450,000 values (1.8 MB).
    let id = s
        .publish(
            A,
            meta("w", FieldQuantity::WindMps, 0, 3),
            (0..3)
                .map(|t| {
                    grid(area, 300, 250, 2, move |c, r, k| {
                        (t * 1000 + c * 500 + r * 3 + k) as f32 * 0.25
                    })
                })
                .collect(),
        )
        .unwrap();
    let ask = bbox(2.0, 3.0, 25.0, 38.0);
    let whole = s.read_grid(&id, ask, 0, 2 * HOUR).unwrap();
    // All parts, as the host asks for them.
    let first = s
        .read_grid_part(A, false, &id, ask, 0, 2 * HOUR, 0, 0)
        .unwrap();
    assert!(first.parts >= 2, "{} parts", first.parts);
    let head = first.head.clone().expect("part 0 has the head");
    assert_eq!(head.valid_times_ms, whole.valid_times_ms);
    assert_eq!(head.area, whole.grids[0].area);
    assert_eq!(
        (head.columns, head.rows),
        (whole.grids[0].columns, whole.grids[0].rows)
    );
    let mut bytes = first.values_le.clone();
    assert!(bytes.len() <= MAX_FIELD_PART_BYTES);
    for p in 1..first.parts {
        let part = s
            .read_grid_part(A, false, &id, ask, 0, 2 * HOUR, p, first.generation)
            .unwrap();
        assert_eq!(part.parts, first.parts);
        assert!(part.head.is_none());
        assert!(part.values_le.len() <= MAX_FIELD_PART_BYTES);
        bytes.extend_from_slice(&part.values_le);
    }
    let got = le_to_floats(&bytes).unwrap();
    let want: Vec<f32> = whole
        .grids
        .iter()
        .flat_map(|g| g.values.iter().copied())
        .collect();
    assert_eq!(got.len(), want.len());
    assert!(got == want, "the parts put together differ from the store");
    // A part past the end does not exist.
    assert!(
        s.read_grid_part(
            A,
            false,
            &id,
            ask,
            0,
            2 * HOUR,
            first.parts,
            first.generation
        )
        .is_err()
    );
    // A replace between two parts: the next part is `Busy`, not a mixture.
    s.replace(
        A,
        &id,
        meta("w", FieldQuantity::WindMps, 0, 3),
        (0..3)
            .map(|_| grid(area, 300, 250, 2, |_, _, _| 9.0))
            .collect(),
    )
    .unwrap();
    assert_eq!(
        s.read_grid_part(A, false, &id, ask, 0, 2 * HOUR, 1, first.generation),
        Err(HostError::Busy)
    );
    // Starting again gives the new data.
    let again = s
        .read_grid_part(A, false, &id, ask, 0, 2 * HOUR, 0, 0)
        .unwrap();
    assert_ne!(again.generation, first.generation);
}

#[test]
fn store_evicts_lru_within_budget_and_tells_owner() {
    let d = TempDir::new().unwrap();
    // 100,000 bytes on disk, 50,000 a plugin; a field is 40,000.
    let s = store_with(d.path(), 100_000, 50_000);
    let a1 = small(&s, A, "a1").unwrap();
    // B reads A's field, so B is told if it goes.
    let b1 = small(&s, B, "b1").unwrap();
    s.sample_for(B, true, std::slice::from_ref(&a1), &[(5.0, 5.0)], 0)
        .unwrap();
    assert_eq!(s.disk_used(), 80_000);
    // A's second dataset does not fit A's half: its own least recently used
    // dataset goes (a1), and A and the reader B are told.
    let a2 = small(&s, A, "a2").unwrap();
    let ids: Vec<String> = s.list(A, true).iter().map(|f| f.id.clone()).collect();
    assert!(
        !ids.contains(&a1) && ids.contains(&a2) && ids.contains(&b1),
        "{ids:?}"
    );
    let notices = s.take_notices();
    let mut told: Vec<&str> = notices.iter().map(|n| n.plugin.as_str()).collect();
    told.sort_unstable();
    assert_eq!(told, vec![A, B]);
    for n in &notices {
        assert_eq!(n.field_id, a1);
        assert_eq!(n.publisher, A);
        assert_eq!(n.dataset, "a1");
        assert_eq!(n.kind, FieldNoticeKind::Evicted);
    }
    assert!(s.take_notices().is_empty(), "taken once");
    assert_eq!(s.disk_used(), 80_000);
    assert!(s.disk_used() <= 100_000);

    // The whole disk: a third plugin's field pushes out the dataset used
    // least recently of anyone's. Read b1 so a2 is older.
    s.sample(std::slice::from_ref(&b1), &[(5.0, 5.0)], 0)
        .unwrap();
    let c1 = small(&s, C, "c1").unwrap();
    let ids: Vec<String> = s.list(A, true).iter().map(|f| f.id.clone()).collect();
    assert!(!ids.contains(&a2), "a2 was the oldest: {ids:?}");
    assert!(ids.contains(&b1) && ids.contains(&c1));
    let notices = s.take_notices();
    assert_eq!(notices.len(), 1);
    assert_eq!(
        (notices[0].plugin.as_str(), notices[0].field_id.as_str()),
        (A, a2.as_str())
    );
    assert!(s.disk_used() <= 100_000);
    // One field bigger than a plugin's half is refused, nothing is evicted.
    let big = bbox(0.0, 0.0, 10.0, 10.0);
    let r = s.publish(
        A,
        meta("big", FieldQuantity::PressureMslPa, 0, 1),
        vec![grid(big, 120, 120, 1, |_, _, _| 1.0)],
    );
    assert_eq!(r, Err(HostError::TooLarge));
    assert!(s.take_notices().is_empty());
    assert_eq!(s.field_count(), 2);
}

#[test]
fn shown_dataset_never_evicted() {
    let d = TempDir::new().unwrap();
    let s = store_with(d.path(), 100_000, 50_000);
    let a1 = small(&s, A, "shown").unwrap();
    s.set_pinned(vec![(A.to_string(), "shown".to_string())]);
    // A's half (50,000) holds one 40,000 field. A second dataset cannot
    // evict the shown one: it is refused.
    assert_eq!(small(&s, A, "next"), Err(HostError::TooLarge));
    assert_eq!(s.field_count(), 1);
    assert!(s.take_notices().is_empty());
    // Other plugins fill the rest of the disk and push each other out,
    // never the shown dataset.
    let b1 = small(&s, B, "b1").unwrap();
    assert_eq!(s.disk_used(), 80_000);
    let c1 = small(&s, C, "c1").expect("the disk has room for 100,000: b1 goes");
    let ids: Vec<String> = s.list(A, true).iter().map(|f| f.id.clone()).collect();
    assert!(
        ids.contains(&a1) && ids.contains(&c1) && !ids.contains(&b1),
        "{ids:?}"
    );
    let told: Vec<String> = s.take_notices().into_iter().map(|n| n.plugin).collect();
    assert_eq!(told, vec![B.to_string()]);
    let b2 = small(&s, B, "b2").expect("c1 goes");
    let ids: Vec<String> = s.list(A, true).iter().map(|f| f.id.clone()).collect();
    assert!(
        ids.contains(&a1) && ids.contains(&b2) && !ids.contains(&c1),
        "{ids:?}"
    );
    assert!(s.disk_used() <= 100_000);
    // Unpinned, it may go.
    s.set_pinned(vec![]);
    small(&s, A, "later").expect("evicts the old one");
    assert!(!s.list(A, false).iter().any(|f| f.id == a1));
}

/// A layer whose pref is on is shown with no call from the app: the store
/// pins its dataset as soon as it is published (after a restart the app has
/// not asked yet).
#[test]
fn pins_follow_the_prefs_on_publish_with_no_app_call() {
    let d = TempDir::new().unwrap();
    let plugins = PluginStore::open(d.path()).unwrap();
    // The choice is kept for the plugin, quantity and level.
    plugins
        .set_field_choice(
            A,
            "test model",
            "PressureMslPa",
            "surface",
            true,
            "isolines",
        )
        .unwrap();
    let plugins = Arc::new(plugins);
    // A's half (50,000) holds one 40,000 field.
    let s = store_with(d.path(), 100_000, 50_000);
    s.set_pin_source(dhruva_engine::plugins::field_render::pin_source(
        plugins,
        Arc::new(|| 0),
    ));
    let a1 = small(&s, A, "shown").unwrap();
    // Nothing else asked: a second dataset must not push it out.
    assert_eq!(small(&s, A, "next"), Err(HostError::TooLarge));
    let ids: Vec<String> = s.list(A, true).iter().map(|f| f.id.clone()).collect();
    assert_eq!(ids, vec![a1.clone()]);
    // Removing it takes the pin with it: the next one fits.
    s.remove(A, &a1).unwrap();
    small(&s, A, "next").expect("room again");
}

/// Two repins that finish in the opposite order: the one that began later
/// has the newer view, and an older list never replaces it.
#[test]
fn an_older_pin_list_never_replaces_a_newer_one() {
    let d = TempDir::new().unwrap();
    let s = store_with(d.path(), 100_000, 50_000);
    small(&s, A, "new").unwrap();
    let (older, newer) = (s.pin_ticket(), s.pin_ticket());
    s.set_pinned_ticket(newer, vec![(A.to_string(), "new".to_string())]);
    s.set_pinned_ticket(older, vec![]);
    assert_eq!(
        small(&s, A, "next"),
        Err(HostError::TooLarge),
        "still pinned"
    );
}

#[test]
fn the_ram_budget_keeps_hot_fields_in_memory_and_drops_the_oldest() {
    let d = TempDir::new().unwrap();
    // 1 MiB of disk, 100,000 bytes of memory: 50,000 a plugin; a field is
    // 40,000 so one fits memory at a time for a plugin.
    let s = store_with(d.path(), 1 << 20, 100_000);
    let a1 = small(&s, A, "a1").unwrap();
    let a2 = small(&s, A, "a2").unwrap();
    s.sample(std::slice::from_ref(&a1), &[(5.0, 5.0)], 0)
        .unwrap();
    assert!(s.in_memory(&a1));
    s.sample(std::slice::from_ref(&a2), &[(5.0, 5.0)], 0)
        .unwrap();
    assert!(s.in_memory(&a2));
    assert!(!s.in_memory(&a1), "A's memory half holds one field");
    assert!(s.ram_used() <= 100_000);
    // Still readable from the file.
    let v = s
        .sample(std::slice::from_ref(&a1), &[(0.0, 10.0)], 0)
        .unwrap();
    near(v[0][0], 198.0, 1e-3);
    // The disk holds both.
    assert_eq!(s.disk_used(), 80_000);
}

/// One field published into two stores alike: `cold` holds too little
/// memory to keep it, `warm` keeps it in memory.
struct TwoStores {
    _d: TempDir,
    cold: FieldStore,
    warm: FieldStore,
}

fn two_stores() -> TwoStores {
    let d = TempDir::new().unwrap();
    let cold = FieldStore::new(
        d.path().join("cold"),
        Budget {
            disk_bytes: 64 << 20,
            ram_bytes: 1 << 10,
        },
    );
    let warm = FieldStore::new(
        d.path().join("warm"),
        Budget {
            disk_bytes: 64 << 20,
            ram_bytes: 64 << 20,
        },
    );
    TwoStores { _d: d, cold, warm }
}

impl TwoStores {
    /// Publish in both; the ids (the same in each store).
    fn publish(&self, m: FieldMeta, area: Bbox, cols: u32, rows: u32) -> String {
        let comps = m.quantity.components();
        let angle = m.quantity.is_angle();
        let grids: Vec<Grid> = (0..m.valid_times_ms.len())
            .map(|step| {
                grid(area, cols, rows, comps, |c, r, k| {
                    let v = (step * 7 + c * 3) as f32 + (r as f32) * 0.25 + (k as f32) * 0.5;
                    if angle { (v * 11.0) % 360.0 } else { v }
                })
            })
            .collect();
        let a = self.cold.publish(A, m.clone(), grids.clone()).unwrap();
        let b = self.warm.publish(A, m, grids).unwrap();
        assert_eq!(a, b);
        a
    }
}

/// 128 x 128 points over an area of `span` degrees from (lat, lon): what
/// one shading tile asks.
fn tile_points(lat: f64, lon: f64, span: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for r in 0..128 {
        for c in 0..128 {
            out.push((
                lat - span * (r as f64 + 0.5) / 128.0,
                lon + span * (c as f64 + 0.5) / 128.0,
            ));
        }
    }
    out
}

fn same(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        assert!(
            (x.is_nan() && y.is_nan()) || x == y,
            "value {i}: {x} from the file, {y} from memory"
        );
    }
}

#[test]
fn a_field_too_large_for_memory_is_sampled_without_a_read_per_point() {
    let t = two_stores();
    // A GFS 0.25° wind over 40° x 40°, 5 steps: 2.6 MB, far over 512 bytes.
    let area = bbox(0.0, -40.0, 40.0, 0.0);
    let mut m = meta("big", FieldQuantity::WindMps, 0, 5);
    m.valid_times_ms = (0..5).map(|i| i * 3 * HOUR).collect();
    let id = t.publish(m, area, 161, 161);
    let ids = std::slice::from_ref(&id);
    let pts = tile_points(30.0, -30.0, 10.0);
    // Between two steps, and on a step (one step read).
    for at in [HOUR + HOUR / 2, 6 * HOUR] {
        let before = t.cold.file_reads(&id);
        let mut got = Vec::new();
        // In the chunks a tile asks for.
        for chunk in pts.chunks(8000) {
            got.extend(t.cold.sample(ids, chunk, at).unwrap().remove(0));
        }
        let reads = t.cold.file_reads(&id) - before;
        assert!(!t.cold.in_memory(&id));
        // Was 2 components x up to 8 taps a point: 262,144 reads.
        assert!(reads <= 64, "{reads} reads for one tile");
        let mut want = Vec::new();
        for chunk in pts.chunks(8000) {
            want.extend(t.warm.sample(ids, chunk, at).unwrap().remove(0));
        }
        assert!(t.warm.in_memory(&id));
        same(&got, &want);
    }
    // The whole field in one go reads in bounded pieces, the same values.
    let all = tile_points(40.0, -40.0, 40.0);
    let before = t.cold.file_reads(&id);
    let got = t.cold.sample(ids, &all[..8000], HOUR).unwrap().remove(0);
    assert!(t.cold.file_reads(&id) - before <= 64);
    same(
        &got,
        &t.warm.sample(ids, &all[..8000], HOUR).unwrap().remove(0),
    );
}

#[test]
fn file_reads_of_angles_and_antimeridian_pairs_match_memory() {
    let t = two_stores();
    // Wave direction (an angle) in two parts across 180°.
    let mut m0 = meta("pair", FieldQuantity::WaveDirMeanFromDeg, 0, 3);
    let mut m1 = m0.clone();
    m1.part = 1;
    m0.valid_times_ms = vec![0, 3 * HOUR, 6 * HOUR];
    m1.valid_times_ms = m0.valid_times_ms.clone();
    let id = t.publish(m0, bbox(-10.0, 170.0, 10.0, 180.0), 41, 81);
    t.publish(m1, bbox(-10.0, -180.0, 10.0, -170.0), 41, 81);
    let ids = std::slice::from_ref(&id);
    let mut pts = Vec::new();
    for r in 0..60 {
        for c in 0..60 {
            let lon = 172.0 + 16.0 * c as f64 / 59.0;
            let lon = if lon > 180.0 { lon - 360.0 } else { lon };
            pts.push((-9.0 + 18.0 * r as f64 / 59.0, lon));
        }
    }
    // Off the area too: NaN from both.
    pts.push((50.0, 175.0));
    for at in [HOUR, 3 * HOUR, 6 * HOUR] {
        let before = t.cold.file_reads(&id);
        let got = t.cold.sample(ids, &pts, at).unwrap().remove(0);
        assert!(t.cold.file_reads(&id) - before <= 64);
        same(&got, &t.warm.sample(ids, &pts, at).unwrap().remove(0));
        assert!(got.last().unwrap().is_nan());
    }
}

#[test]
fn memory_kept_never_passes_the_budget_with_many_readers() {
    let d = TempDir::new().unwrap();
    // 100,000 bytes of memory: 50,000 for A; each field is 40,000.
    let s = Arc::new(store_with(d.path(), 1 << 20, 100_000));
    let ids: Vec<String> = (0..4)
        .map(|k| small(&s, A, &format!("f{k}")).unwrap())
        .collect();
    let peak = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let (s, ids, peak) = (s.clone(), ids.clone(), peak.clone());
            std::thread::spawn(move || {
                for k in 0..200 {
                    let id = &ids[(n + k) % ids.len()];
                    s.sample(std::slice::from_ref(id), &[(5.0, 5.0)], 0)
                        .unwrap();
                    peak.fetch_max(s.ram_used(), std::sync::atomic::Ordering::Relaxed);
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let peak = peak.load(std::sync::atomic::Ordering::Relaxed);
    assert!(peak <= 50_000, "{peak} bytes kept in memory for one plugin");
}

#[test]
fn an_upload_is_checked_part_by_part() {
    let (_d, s) = store();
    let head = FieldHead {
        replaces: None,
        meta: meta("up", FieldQuantity::PressureMslPa, 0, 1),
        area: bbox(0.0, 0.0, 1.0, 1.0),
        columns: 4,
        rows: 4,
    };
    let part = |seq: u32, head: Option<FieldHead>, n: usize| FieldPart {
        upload: 7,
        seq,
        head,
        values_le: vec![0u8; n],
    };
    // Parts out of order drop the upload.
    s.upload_part(A, part(0, Some(head.clone()), 32)).unwrap();
    assert_eq!(s.pending_uploads(), 1);
    assert!(s.upload_part(A, part(2, None, 32)).is_err());
    assert_eq!(s.pending_uploads(), 0);
    // A commit before all values arrived is refused and drops it.
    s.upload_part(A, part(0, Some(head.clone()), 32)).unwrap();
    let r = s.upload_commit(A, 7, 1);
    assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
    assert_eq!(s.pending_uploads(), 0);
    // A wrong count of parts too.
    s.upload_part(A, part(0, Some(head.clone()), 32)).unwrap();
    s.upload_part(A, part(1, None, 32)).unwrap();
    assert!(s.upload_commit(A, 7, 3).is_err());
    // More values than the grids need.
    s.upload_part(A, part(0, Some(head.clone()), 32)).unwrap();
    assert!(s.upload_part(A, part(1, None, 64)).is_err());
    // A part whose size is not whole values.
    assert!(s.upload_part(A, part(0, Some(head.clone()), 5)).is_err());
    // A restarted upload number drops the half-sent one.
    s.upload_part(A, part(0, Some(head.clone()), 32)).unwrap();
    s.upload_part(A, part(0, Some(head.clone()), 0)).unwrap();
    assert_eq!(s.pending_uploads(), 1);
    // A new part 0 makes the plugin's older half-sent uploads stale: only
    // the newest is kept (the host sends one field at a time).
    let mut h2 = head.clone();
    h2.meta.dataset = "up2".into();
    let mut h3 = head.clone();
    h3.meta.dataset = "up3".into();
    s.upload_part(
        A,
        FieldPart {
            upload: 8,
            ..part(0, Some(h2), 0)
        },
    )
    .unwrap();
    assert_eq!(s.pending_uploads(), 1);
    s.upload_part(
        A,
        FieldPart {
            upload: 9,
            ..part(0, Some(h3), 0)
        },
    )
    .unwrap();
    assert_eq!(s.pending_uploads(), 1);
    // A stopped plugin's half-sent uploads go, and their files.
    s.abort_uploads(A);
    assert_eq!(s.pending_uploads(), 0);
    assert_eq!(s.disk_used(), 0);
    let left: Vec<_> = std::fs::read_dir(s.dir()).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    // A good one completes.
    s.upload_part(A, part(0, Some(head.clone()), 32)).unwrap();
    s.upload_part(A, part(1, None, 32)).unwrap();
    s.upload_commit(A, 7, 2).unwrap();
    assert_eq!(s.field_count(), 1);
}

#[test]
fn field_files_are_removed_with_their_field() {
    let (_d, s) = store();
    let id = small(&s, A, "x").unwrap();
    let files = |s: &FieldStore| std::fs::read_dir(s.dir()).unwrap().count();
    assert_eq!(files(&s), 1);
    // A reader holding the old data keeps it across a replace.
    s.remove(A, &id).unwrap();
    assert_eq!(files(&s), 0);
    assert_eq!(s.disk_used(), 0);
    assert!(s.remove(A, &id).is_err());
    small(&s, A, "d1").unwrap();
    small(&s, A, "d2").unwrap();
    s.remove_dataset(A, "d1").unwrap();
    assert_eq!(s.field_count(), 1);
    s.remove_plugin(A);
    assert_eq!(s.field_count(), 0);
    assert_eq!(files(&s), 0);
}

// ---------------------------------------------------------------- through the engine

struct FakeCode;

impl PluginCode for FakeCode {
    fn wasm(&self, id: &str) -> std::io::Result<Vec<u8>> {
        Ok(format!("wasm:{id}").into_bytes())
    }
}

fn plug(id: &str, perms: &[Permission]) -> InstalledPlugin {
    InstalledPlugin {
        id: id.to_string(),
        version: "1.0.0".into(),
        sha256: [1; 32],
        key: None,
        source: InstallSource::File,
        on: true,
        granted: perms.to_vec(),
        revoked: vec![],
        memory_bytes: 128 << 20,
        storage_bytes: 64 << 20,
        licence: "MIT".into(),
        host: HostKind::Gpl,
        notices_muted: false,
    }
}

struct Rig {
    _dir: TempDir,
    hosts: Receiver<FakeHost>,
    engine: Engine,
    next_req: Mutex<u64>,
}

impl Rig {
    fn new(plugins: Vec<InstalledPlugin>) -> Rig {
        Rig::prepared(plugins, |_| {})
    }

    /// `prepare` gets the engine's data folder before the engine starts.
    fn prepared(plugins: Vec<InstalledPlugin>, prepare: impl FnOnce(&Path)) -> Rig {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        {
            let store = PluginStore::open(&data).unwrap();
            for p in &plugins {
                store.upsert(p).unwrap();
            }
        }
        prepare(&data);
        let clock = FakeClock::new();
        let time = PluginTime::test();
        let (launcher, hosts) = FakeLauncher::new();
        let mut cfg = common::config(dir.path(), &clock);
        cfg.plugin_launcher = Some(Arc::new(launcher));
        cfg.plugin_hooks = PluginHooks {
            time: Some(time),
            code: Some(Arc::new(FakeCode) as Arc<dyn PluginCode>),
            ..Default::default()
        };
        let engine = common::open(cfg);
        Rig {
            _dir: dir,
            hosts,
            engine,
            next_req: Mutex::new(1),
        }
    }

    fn up(&self, ids: &[&str]) -> FakeHost {
        let h = self.hosts.recv_timeout(WAIT).expect("a host was launched");
        h.wait_for(WAIT, |m| matches!(m, ToHost::Hello { .. }))
            .expect("hello");
        for _ in ids {
            let Some(ToHost::Load { plugin, .. }) =
                h.wait_for(WAIT, |m| matches!(m, ToHost::Load { .. }))
            else {
                panic!("no load")
            };
            h.send(&FromHost::Loaded {
                plugin,
                offers: Offers {
                    layers: vec![],
                    panels: vec![],
                    commands: vec![],
                    settings_schema: None,
                    wants: vec![EventKind::Fix],
                },
                compiled: None,
                tools: Vec::new(),
            });
        }
        for id in ids {
            wait_until(&format!("{id} running"), || {
                self.engine
                    .plugin_states()
                    .iter()
                    .any(|(i, s)| i == id && *s == PluginState::Running)
            });
        }
        h
    }

    fn ask(&self, h: &FakeHost, plugin: &str, request: Request) -> Result<Reply, HostError> {
        let n = {
            let mut g = self.next_req.lock().unwrap();
            *g += 1;
            *g
        };
        h.send(&FromHost::Request {
            plugin: PluginId(plugin.into()),
            req: ReqId(n),
            request,
        });
        let Some(ToHost::Reply { result, .. }) = h.wait_for(
            WAIT,
            |m| matches!(m, ToHost::Reply { req, .. } if req.0 == n),
        ) else {
            panic!("no answer to {n}")
        };
        result
    }

    /// Publish a small pressure field over the protocol, as the host does:
    /// a part and a commit.
    fn publish(&self, h: &FakeHost, plugin: &str, dataset: &str) -> Result<String, HostError> {
        let head = FieldHead {
            replaces: None,
            meta: meta(dataset, FieldQuantity::PressureMslPa, 0, 1),
            area: bbox(0.0, 0.0, 10.0, 10.0),
            columns: 3,
            rows: 3,
        };
        self.ask(
            h,
            plugin,
            Request::FieldPart(FieldPart {
                upload: 0,
                seq: 0,
                head: Some(head),
                values_le: floats_to_le(&[1.0; 9]),
            }),
        )?;
        match self.ask(
            h,
            plugin,
            Request::FieldCommit {
                upload: 0,
                parts: 1,
            },
        )? {
            Reply::FieldId(id) => Ok(id),
            other => panic!("{other:?}"),
        }
    }
}

fn listed(r: Result<Reply, HostError>) -> Vec<FieldInfo> {
    match r {
        Ok(Reply::Fields(v)) => v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn publisher_stamped_by_engine() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up(&[A, B]);
    let ida = r.publish(&h, A, "run1").unwrap();
    let idb = r.publish(&h, B, "run1").unwrap();
    assert_ne!(ida, idb);
    // The ids are the engine's, and each plugin sees its own with its own
    // name as the publisher.
    let mine = listed(r.ask(&h, A, Request::FieldsList));
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].id, ida);
    assert_eq!(mine[0].publisher, A);
    let theirs = listed(r.ask(&h, B, Request::FieldsList));
    assert_eq!(theirs[0].publisher, B);
    // The engine's store says the same.
    let store = r.engine.plugin_fields().unwrap();
    let all = store.list("someone", true);
    assert_eq!(
        all.len(),
        2,
        "two plugins publishing the same thing are both listed"
    );
    let mut who: Vec<&str> = all.iter().map(|f| f.publisher.as_str()).collect();
    who.sort_unstable();
    assert_eq!(who, vec![A, B]);
    // A plugin cannot remove another's field.
    assert!(matches!(
        r.ask(&h, B, Request::FieldRemove(ida.clone())),
        Err(HostError::InvalidInput(_))
    ));
    r.ask(&h, A, Request::FieldRemove(ida)).unwrap();
    assert_eq!(store.list("x", true).len(), 1);
}

#[test]
fn fields_read_needs_permission() {
    let r = Rig::new(vec![
        plug(A, &[]),
        plug(B, &[]),
        plug(C, &[Permission::FieldsRead]),
    ]);
    let h = r.up(&[A, B, C]);
    let ida = r.publish(&h, A, "run1").unwrap();
    // A reads its own with no permission.
    let sample = |plugin: &str, id: &str| {
        r.ask(
            &h,
            plugin,
            Request::FieldsSample {
                ids: vec![id.to_string()],
                points: vec![LatLon {
                    lat_deg: 5.0,
                    lon_deg: 5.0,
                }],
                time_ms: 0,
            },
        )
    };
    assert!(matches!(sample(A, &ida), Ok(Reply::Samples(_))));
    let read = |plugin: &str, id: &str| {
        r.ask(
            &h,
            plugin,
            Request::FieldsRead {
                id: id.to_string(),
                area: bbox(0.0, 0.0, 10.0, 10.0),
                from_ms: 0,
                to_ms: 0,
                part: 0,
                generation: 0,
            },
        )
    };
    assert!(matches!(read(A, &ida), Ok(Reply::GridPart(_))));
    // B has no permission: it does not see A's field, and cannot read it.
    assert!(listed(r.ask(&h, B, Request::FieldsList)).is_empty());
    assert_eq!(sample(B, &ida), Err(HostError::NotAllowed));
    assert_eq!(read(B, &ida), Err(HostError::NotAllowed));
    // C has it: sees A's field, samples it and reads it.
    let seen = listed(r.ask(&h, C, Request::FieldsList));
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].publisher, A);
    match sample(C, &ida) {
        Ok(Reply::Samples(v)) => {
            let values = le_to_floats(&v[0].0).unwrap();
            assert_eq!(values.len(), 1);
            near(values[0], 1.0, 1e-6);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(read(C, &ida), Ok(Reply::GridPart(_))));
    // Reading is not writing: C still cannot remove it.
    assert!(r.ask(&h, C, Request::FieldRemove(ida.clone())).is_err());
    // Taking the permission back takes effect on the next request.
    r.engine
        .plugin_revoke(C, Permission::FieldsRead, true)
        .unwrap();
    assert!(listed(r.ask(&h, C, Request::FieldsList)).is_empty());
    assert_eq!(sample(C, &ida), Err(HostError::NotAllowed));
    // No strike for any of it.
    for id in [A, B, C] {
        assert!(
            r.engine
                .plugin_states()
                .iter()
                .any(|(i, s)| i == id && *s == PluginState::Running),
            "{id} still runs"
        );
    }
}

#[test]
fn the_engine_checks_what_a_host_sends() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    // A bad head, a commit with nothing sent, a part of a field never begun.
    let mut bad = FieldHead {
        replaces: None,
        meta: meta("ds", FieldQuantity::PressureMslPa, 0, 1),
        area: bbox(0.0, 0.0, 10.0, 10.0),
        columns: 3,
        rows: 3,
    };
    bad.area.east_deg = 250.0;
    let r1 = r.ask(
        &h,
        A,
        Request::FieldPart(FieldPart {
            upload: 0,
            seq: 0,
            head: Some(bad),
            values_le: vec![],
        }),
    );
    assert!(matches!(r1, Err(HostError::InvalidInput(_))), "{r1:?}");
    assert!(matches!(
        r.ask(
            &h,
            A,
            Request::FieldCommit {
                upload: 0,
                parts: 1
            }
        ),
        Err(HostError::InvalidInput(_))
    ));
    assert!(matches!(
        r.ask(
            &h,
            A,
            Request::FieldPart(FieldPart {
                upload: 4,
                seq: 3,
                head: None,
                values_le: vec![0; 4],
            })
        ),
        Err(HostError::InvalidInput(_))
    ));
    // Nothing was stored, and the plugin is not struck.
    assert_eq!(r.engine.plugin_fields().unwrap().field_count(), 0);
    assert!(
        r.engine
            .plugin_states()
            .iter()
            .any(|(i, s)| i == A && *s == PluginState::Running)
    );
}

#[test]
fn a_plugin_that_is_turned_off_loses_its_fields() {
    let r = Rig::new(vec![plug(A, &[]), plug(B, &[])]);
    let h = r.up(&[A, B]);
    r.publish(&h, A, "run1").unwrap();
    r.publish(&h, B, "run1").unwrap();
    let store = r.engine.plugin_fields().unwrap();
    assert_eq!(store.field_count(), 2);
    r.engine.plugin_set_on(A, false).unwrap();
    wait_until("A's field is gone", || store.field_count() == 1);
    assert_eq!(store.list("x", true)[0].publisher, B);
}

#[test]
fn field_cache_emptied_at_start() {
    let r = Rig::prepared(vec![plug(A, &[])], |data| {
        let cache = data.join("field-cache");
        std::fs::create_dir_all(cache.join("old")).unwrap();
        std::fs::write(cache.join("f1.f32"), vec![0u8; 1000]).unwrap();
        std::fs::write(cache.join("up-3.part"), b"x").unwrap();
        std::fs::write(cache.join("old/deep"), b"y").unwrap();
    });
    let cache = r._dir.path().join("data").join("field-cache");
    assert!(cache.is_dir());
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
    let store = r.engine.plugin_fields().unwrap();
    assert_eq!(store.field_count(), 0);
    assert_eq!(store.disk_used(), 0);
    assert_eq!(store.dir(), cache);
}

#[test]
fn a_link_in_the_place_of_the_cache_is_not_followed() {
    let outside = TempDir::new().unwrap();
    std::fs::write(outside.path().join("keep"), b"mine").unwrap();
    let target = outside.path().to_path_buf();
    let r = Rig::prepared(vec![plug(A, &[])], move |data| {
        std::os::unix::fs::symlink(&target, data.join("field-cache")).unwrap();
    });
    let cache = r._dir.path().join("data").join("field-cache");
    assert!(cache.is_dir());
    assert!(!cache.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read(outside.path().join("keep")).unwrap(), b"mine");
    drop(r);
}

#[test]
fn values_at_gives_what_is_shown_only() {
    let (_d, s) = store();
    let area = bbox(0.0, 0.0, 10.0, 10.0);
    s.publish(
        A,
        meta("run", FieldQuantity::WindMps, 0, 1),
        vec![grid(
            area,
            3,
            3,
            2,
            |c, _, _| if c == 0 { 3.0 } else { 4.0 },
        )],
    )
    .unwrap();
    s.publish(
        A,
        meta("run", FieldQuantity::PressureMslPa, 0, 1),
        vec![grid(area, 3, 3, 1, |_, _, _| 101_300.0)],
    )
    .unwrap();
    s.publish(
        B,
        meta("other", FieldQuantity::PressureMslPa, 0, 1),
        vec![grid(area, 3, 3, 1, |_, _, _| 5.0)],
    )
    .unwrap();
    // Nothing is shown yet.
    assert!(s.values_at(5.0, 5.0, 0).unwrap().is_empty());
    s.set_pinned(vec![(A.to_string(), "run".to_string())]);
    let v = s.values_at(5.0, 5.0, 0).unwrap();
    assert_eq!(v.len(), 2);
    let wind = v
        .iter()
        .find(|p| p.quantity == FieldQuantity::WindMps)
        .unwrap();
    assert_eq!(wind.values, vec![3.0, 4.0]);
    assert_eq!(wind.publisher, A);
    assert_eq!(wind.source, "test model");
    assert_eq!(wind.run_time_ms, 5 * HOUR);
    // Outside the area, or at a time with no data: nothing.
    assert!(s.values_at(50.0, 5.0, 0).unwrap().is_empty());
    assert!(s.values_at(5.0, 5.0, 10 * HOUR).unwrap().is_empty());
    assert!(s.values_at(f64::NAN, 5.0, 0).is_err());
}

// ---------------------------------------------------------------- the whole chain, a real guest

struct WasmCode(Vec<u8>);

impl PluginCode for WasmCode {
    fn wasm(&self, _id: &str) -> std::io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
}

/// An engine with the real host (in this process) and the real
/// `field-probe` plugin. What the plugin logs is collected.
fn probe_engine() -> (TempDir, Engine, Arc<Mutex<Vec<String>>>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/plugins/field-probe.wasm");
    let wasm = std::fs::read(&path).unwrap_or_else(|_| {
        panic!("build the test plugins first: scripts/build-plugins.sh ({path:?})")
    });
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    PluginStore::open(&data)
        .unwrap()
        .upsert(&plug(A, &[]))
        .unwrap();
    let mut cfg = common::config(dir.path(), &FakeClock::new());
    cfg.plugin_launcher = Some(Arc::new(dhruva_engine::plugins::InProcessLauncher::new()));
    cfg.plugin_hooks = PluginHooks {
        code: Some(Arc::new(WasmCode(wasm))),
        ..Default::default()
    };
    let e = common::open(cfg);
    let logs = Arc::new(Mutex::new(Vec::new()));
    let sink = logs.clone();
    e.plugin_set_log_sink(Arc::new(move |l: &str| {
        sink.lock().unwrap().push(l.to_string())
    }));
    (dir, e, logs)
}

/// Run the job `name` of `field-probe` and give back the lines it logged
/// (`<step> <result>`, without the `end` line). The first compile of the
/// component takes a while in a debug build.
fn run_script(e: &Engine, logs: &Mutex<Vec<String>>, job: u64, name: &str) -> Vec<String> {
    let end = Instant::now() + Duration::from_secs(300);
    wait_until("the probe runs", || {
        e.plugin_states()
            .iter()
            .any(|(i, s)| i == A && *s == PluginState::Running)
    });
    let mark = format!("script {name} ");
    let mut last = None::<Instant>;
    loop {
        let lines: Vec<String> = logs
            .lock()
            .unwrap()
            .iter()
            .filter_map(|l| l.split_once(&mark).map(|(_, r)| r.to_string()))
            .collect();
        if lines.iter().any(|l| l.starts_with("end")) {
            return lines
                .into_iter()
                .filter(|l| !l.starts_with("end"))
                .collect();
        }
        assert!(Instant::now() < end, "the job never ended: {lines:?}");
        // Sent again until it has begun: a start is dropped while a call runs.
        if lines.is_empty() && last.is_none_or(|t| t.elapsed() >= Duration::from_millis(300)) {
            e.plugin_test_start_job(A, job, name);
            last = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The value the probe's big field has at (step, component, row, column).
fn probe_value(step: usize, comp: usize, row: u32, col: u32) -> f32 {
    step as f32 * 1000.0 + comp as f32 * 500.0 + ((row * 7 + col * 3) % 251) as f32
}

#[test]
fn publish_large_field_arrives_in_parts_and_reads_back_equal() {
    let (_dir, e, logs) = probe_engine();
    let lines = run_script(&e, &logs, 1, "big");
    let step = |s: &str| {
        lines
            .iter()
            .find(|l| l.starts_with(s))
            .unwrap_or_else(|| panic!("no {s} line in {lines:?}"))
            .clone()
    };
    // 4 steps of 400 x 367 points, u and v: 4,697,600 bytes, over two
    // messages' worth, so it crossed the socket in parts.
    let bytes = 4 * 2 * 400 * 367 * 4;
    assert_eq!(bytes, 4_697_600);
    assert!(bytes > MAX_HOST_MSG_BODY);
    let publish = step("publish");
    assert!(publish.starts_with("publish ok fld-"), "{publish}");
    let id = publish.trim_start_matches("publish ok ").to_string();
    // The guest listed it with the publisher the engine stamped.
    let list = step("list");
    assert!(list.contains(&format!("{id}:{A}:400x367")), "{list}");
    // The guest read every value back, and a cut of it.
    let read = step("read-back");
    assert!(read.starts_with("read-back equal total=1174400"), "{read}");
    assert_eq!(step("cut"), "cut equal");

    // The engine's store holds what was sent, byte for byte.
    let store = e.plugin_fields().unwrap();
    assert_eq!(store.field_count(), 1);
    assert_eq!(store.disk_used(), bytes as u64);
    let set = store
        .read_grid(
            &id,
            Bbox {
                south_deg: 20.0,
                west_deg: -40.0,
                north_deg: 55.0,
                east_deg: -5.0,
            },
            0,
            3 * HOUR,
        )
        .unwrap();
    assert_eq!(set.grids.len(), 4);
    for (s, g) in set.grids.iter().enumerate() {
        assert_eq!((g.columns, g.rows), (400, 367));
        for c in 0..2usize {
            for r in 0..367u32 {
                for k in 0..400u32 {
                    let at = c * 400 * 367 + (r * 400 + k) as usize;
                    assert_eq!(g.values[at], probe_value(s, c, r, k), "{s} {c} {r} {k}");
                }
            }
        }
    }
    // What the guest sampled is what the store gives.
    let want = store
        .sample(std::slice::from_ref(&id), &[(35.5, -20.25)], HOUR / 2)
        .unwrap();
    assert_eq!(step("sample"), format!("sample {want:?}"));
    // Listing and removing work through the chain too.
    let lines = run_script(&e, &logs, 2, "list");
    assert!(lines.iter().any(|l| l == "count 1"), "{lines:?}");
    let lines = run_script(&e, &logs, 3, &format!("remove:{id}"));
    assert!(lines.iter().any(|l| l.contains("Ok(())")), "{lines:?}");
    assert_eq!(store.field_count(), 0);
    assert_eq!(store.disk_used(), 0);
}

#[test]
fn bad_fields_from_a_real_guest_are_refused_by_the_host_and_store_nothing() {
    let (_dir, e, logs) = probe_engine();
    let lines = run_script(&e, &logs, 1, "bad");
    let step = |s: &str| {
        lines
            .iter()
            .find(|l| l.starts_with(s))
            .unwrap_or_else(|| panic!("no {s} line in {lines:?}"))
            .clone()
    };
    assert!(step("size").contains("InvalidInput") && step("size").contains("values"));
    assert!(step("nan").contains("InvalidInput") && step("nan").contains("number"));
    assert!(step("lon").contains("InvalidInput") && step("lon").contains("outside the globe"));
    assert!(step("times").contains("InvalidInput") && step("times").contains("ascending"));
    assert_eq!(step("steps"), "steps Some(HostError::TooLarge)");
    let store = e.plugin_fields().unwrap();
    assert_eq!(store.field_count(), 0);
    assert_eq!(store.pending_uploads(), 0);
    assert_eq!(store.disk_used(), 0);
    // The plugin is not struck for its mistakes.
    assert!(
        e.plugin_states()
            .iter()
            .any(|(i, s)| i == A && *s == PluginState::Running)
    );
}

// ---------------------------------------------------------------- abandoned uploads

/// The head of a field of `cols` x `rows` points, one step.
fn head_of(dataset: &str, cols: u32, rows: u32) -> FieldHead {
    FieldHead {
        replaces: None,
        meta: meta(dataset, FieldQuantity::PressureMslPa, 0, 1),
        area: bbox(0.0, 0.0, 10.0, 10.0),
        columns: cols,
        rows,
    }
}

fn part0(upload: u32, head: FieldHead, bytes: usize) -> FieldPart {
    FieldPart {
        upload,
        seq: 0,
        head: Some(head),
        values_le: vec![0u8; bytes],
    }
}

/// 4,000 bytes of disk: 2,000 for a plugin.
fn tight() -> (TempDir, FieldStore) {
    let d = TempDir::new().unwrap();
    let s = store_with(d.path(), 4_000, 4_000);
    (d, s)
}

fn publish_small(s: &FieldStore, ds: &str) -> Result<String, HostError> {
    // 10 x 10 points: 400 bytes.
    s.publish(
        A,
        meta(ds, FieldQuantity::PressureMslPa, 0, 1),
        vec![grid(bbox(0.0, 0.0, 10.0, 10.0), 10, 10, 1, |_, r, c| {
            (r + c) as f32
        })],
    )
}

#[test]
fn abandoned_upload_never_costs_a_good_dataset() {
    let (_d, s) = tight();
    publish_small(&s, "keep").unwrap();
    // A big field of which only part 0 ever arrives (part 1 got "busy" and
    // the host's abort was lost): 15 x 25 points, 1,500 bytes held.
    s.upload_part(A, part0(1, head_of("ghost", 15, 25), 400))
        .unwrap();
    assert_eq!(s.pending_uploads(), 1);
    assert_eq!(s.plugin_bytes(A), 400 + 1_500);
    // The plugin publishes again. 400 + 1,500 + 400 is over its 2,000, but
    // the ghost is stale, so the good dataset stays.
    publish_small(&s, "next").unwrap();
    let names: Vec<String> = s
        .list(A, false)
        .into_iter()
        .map(|f| f.meta.dataset)
        .collect();
    assert!(names.contains(&"keep".to_string()), "{names:?}");
    assert!(names.contains(&"next".to_string()), "{names:?}");
    assert_eq!(s.pending_uploads(), 0);
    assert_eq!(s.plugin_bytes(A), 800);
    assert_eq!(s.take_notices().len(), 0, "nothing was evicted");
}

#[test]
fn a_bad_part_zero_keeps_the_good_upload() {
    let (_d, s) = tight();
    publish_small(&s, "have").unwrap();
    s.upload_part(A, part0(1, head_of("good", 10, 10), 200))
        .unwrap();
    // A first part for a dataset that exists, one with a bad grid and one
    // that replaces a field that is not there: each refused, none costs the
    // good upload anything.
    let r = s.upload_part(A, part0(2, head_of("have", 10, 10), 0));
    assert!(matches!(r, Err(HostError::InvalidInput(_))), "{r:?}");
    let r = s.upload_part(A, part0(3, head_of("bad", 1, 1), 0));
    assert!(r.is_err());
    let mut rep = head_of("other", 10, 10);
    rep.replaces = Some("fld-99".into());
    assert!(s.upload_part(A, part0(4, rep, 0)).is_err());
    assert_eq!(s.pending_uploads(), 1);
    s.upload_part(
        A,
        FieldPart {
            upload: 1,
            seq: 1,
            head: None,
            values_le: vec![0u8; 200],
        },
    )
    .unwrap();
    s.upload_commit(A, 1, 2).unwrap();
    assert_eq!(s.field_count(), 2);
}

#[test]
fn a_new_part_zero_stales_only_the_same_plugins_uploads() {
    let (_d, s) = tight();
    s.upload_part(A, part0(1, head_of("a1", 10, 10), 0))
        .unwrap();
    s.upload_part(B, part0(1, head_of("b1", 10, 10), 0))
        .unwrap();
    assert_eq!(s.pending_uploads(), 2);
    s.upload_part(A, part0(2, head_of("a2", 10, 10), 0))
        .unwrap();
    assert_eq!(s.pending_uploads(), 2, "A's old one went, B's stayed");
    // A's old upload number is gone: its next part is refused.
    let r = s.upload_part(
        A,
        FieldPart {
            upload: 1,
            seq: 1,
            head: None,
            values_le: vec![0u8; 4],
        },
    );
    assert!(r.is_err());
    // B's carries on.
    s.upload_part(
        B,
        FieldPart {
            upload: 1,
            seq: 1,
            head: None,
            values_le: vec![0u8; 400],
        },
    )
    .unwrap();
}

#[test]
fn field_abort_request_drops_the_upload_and_its_file() {
    let r = Rig::new(vec![plug(A, &[])]);
    let h = r.up(&[A]);
    let store = r.engine.plugin_fields().unwrap();
    let p = FieldPart {
        upload: 5,
        seq: 0,
        head: Some(head_of("ab", 100, 100)),
        values_le: vec![0u8; 400],
    };
    assert!(matches!(
        r.ask(&h, A, Request::FieldPart(p)),
        Ok(Reply::Done)
    ));
    assert_eq!(store.pending_uploads(), 1);
    assert_eq!(store.disk_used(), 40_000);
    assert!(matches!(
        r.ask(&h, A, Request::FieldAbort { upload: 5 }),
        Ok(Reply::Done)
    ));
    assert_eq!(store.pending_uploads(), 0);
    assert_eq!(store.disk_used(), 0);
    assert_eq!(std::fs::read_dir(store.dir()).unwrap().count(), 0);
    // An abort of an upload that is not there is not an error.
    assert!(matches!(
        r.ask(&h, A, Request::FieldAbort { upload: 5 }),
        Ok(Reply::Done)
    ));
}

// ---------------------------------------------------------------- weather at a point (Task B4)

mod weather_at {
    use super::rig::{self, Rig};
    use dhruva_engine::plugins::field_render::{WeatherNumber, WeatherValue};
    use dhruva_plugin_protocol::*;

    const HOUR: i64 = 3_600_000;
    const T0: i64 = 1_700_000_000_000;
    const A: &str = "org.a";
    const B: &str = "org.b";

    fn rig() -> Rig {
        let r = Rig::new(vec![rig::plug(A), rig::plug(B)]);
        r.engine.set_chart_time(Some(T0 + HOUR));
        r
    }

    /// Publish a field over (0..10, 0..10) with two steps; `f` gives the
    /// value of each component.
    fn publish(r: &Rig, who: &str, ds: &str, q: FieldQuantity, f: impl Fn(usize) -> f32) {
        let area = Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 10.0,
            east_deg: 10.0,
        };
        let grids = (0..2)
            .map(|_| {
                let mut values = Vec::new();
                for comp in 0..q.components() {
                    values.extend(std::iter::repeat_n(f(comp), 9));
                }
                Grid {
                    area,
                    columns: 3,
                    rows: 3,
                    values,
                }
            })
            .collect();
        r.engine
            .plugin_fields()
            .unwrap()
            .publish(
                who,
                FieldMeta {
                    dataset: ds.into(),
                    quantity: q,
                    level: FieldLevel::Surface,
                    part: 0,
                    run_time_ms: T0,
                    valid_times_ms: vec![T0, T0 + 3 * HOUR],
                    source: "Test model".into(),
                },
                grids,
            )
            .unwrap();
    }

    fn on(r: &Rig, q: FieldQuantity, who: &str) {
        let l = r
            .engine
            .field_layers()
            .into_iter()
            .find(|l| l.quantity == q && l.publisher == who)
            .expect("a layer");
        r.engine.set_field_layer(&l.id, true, l.look).unwrap();
    }

    fn quantities(v: &[WeatherValue]) -> Vec<FieldQuantity> {
        v.iter().map(|w| w.quantity).collect()
    }

    #[test]
    fn weather_at_point_reads_every_shown_field() {
        let r = rig();
        // Published in a mixed order; the answer comes in the sailing order.
        publish(&r, A, "gfs", FieldQuantity::PressureMslPa, |_| 101_300.0);
        publish(&r, A, "gfs", FieldQuantity::GustMps, |_| 12.0);
        publish(&r, A, "gfs", FieldQuantity::WindMps, |c| [3.0, 4.0][c]);
        publish(&r, B, "other", FieldQuantity::PressureMslPa, |_| 100_000.0);
        publish(&r, A, "gfs", FieldQuantity::WaveHeightM, |_| 2.0);
        on(&r, FieldQuantity::PressureMslPa, A);
        on(&r, FieldQuantity::PressureMslPa, B);
        on(&r, FieldQuantity::WindMps, A);
        // No plugin has a fault: no layer is marked stopped.
        assert!(r.engine.field_layers().iter().all(|l| !l.stopped));
        // The gust and the wave height are published but not shown, though
        // they are in a dataset that has layers on.
        let v = r.engine.weather_at(5.0, 5.0);
        assert_eq!(
            quantities(&v),
            vec![
                FieldQuantity::WindMps,
                FieldQuantity::PressureMslPa,
                FieldQuantity::PressureMslPa
            ]
        );
        assert_eq!(v[0].value, WeatherNumber::Vector { u: 3.0, v: 4.0 });
        assert_eq!(v[0].source, "Test model");
        assert_eq!(v[0].run_ms, T0);
        assert_eq!(v[0].valid_ms, T0 + HOUR);
        assert_eq!(v[0].step_offset_h, 1.0);
        assert_eq!(v[1].value, WeatherNumber::Scalar(101_300.0));
        assert_eq!(v[2].value, WeatherNumber::Scalar(100_000.0));
        // Stable between calls.
        assert_eq!(r.engine.weather_at(5.0, 5.0), v);
        // The chart time moves the answer; the offset is one decimal.
        r.engine.set_chart_time(Some(T0 + HOUR + HOUR / 4));
        let w = r.engine.weather_at(5.0, 5.0);
        assert_eq!(w[0].valid_ms, T0 + HOUR + HOUR / 4);
        assert_eq!(w[0].step_offset_h, 1.3);
    }

    #[test]
    fn hostile_times_are_refused_and_never_overflow() {
        let r = rig();
        let fields = r.engine.plugin_fields().unwrap();
        let area = Bbox {
            south_deg: 0.0,
            west_deg: 0.0,
            north_deg: 10.0,
            east_deg: 10.0,
        };
        let grid = || Grid {
            area,
            columns: 2,
            rows: 2,
            values: vec![1.0; 4],
        };
        for (run, times) in [
            (i64::MIN, vec![T0]),
            (T0, vec![i64::MIN]),
            (T0, vec![i64::MAX]),
            (i64::MAX, vec![T0]),
        ] {
            let got = fields.publish(
                A,
                FieldMeta {
                    dataset: "bad".into(),
                    quantity: FieldQuantity::PressureMslPa,
                    level: FieldLevel::Surface,
                    part: 0,
                    run_time_ms: run,
                    valid_times_ms: times.clone(),
                    source: "Test model".into(),
                },
                vec![grid()],
            );
            assert!(
                matches!(got, Err(HostError::InvalidInput(_))),
                "run {run}, times {times:?}: {got:?}"
            );
        }
        // A good field read at extreme chart times: nothing, and no panic.
        publish(&r, A, "gfs", FieldQuantity::PressureMslPa, |_| 101_300.0);
        on(&r, FieldQuantity::PressureMslPa, A);
        for at in [i64::MIN, i64::MIN + 1, -1, i64::MAX - 1, i64::MAX] {
            r.engine.set_chart_time(Some(at));
            assert!(r.engine.weather_at(5.0, 5.0).is_empty(), "at {at}");
        }
    }

    #[test]
    fn weather_at_outside_dataset_is_empty() {
        let r = rig();
        publish(&r, A, "gfs", FieldQuantity::WindMps, |_| 1.0);
        on(&r, FieldQuantity::WindMps, A);
        assert_eq!(r.engine.weather_at(5.0, 5.0).len(), 1);
        // Off the area.
        assert!(r.engine.weather_at(50.0, 5.0).is_empty());
        // Out of the time range.
        r.engine.set_chart_time(Some(T0 + 10 * HOUR));
        assert!(r.engine.weather_at(5.0, 5.0).is_empty());
        // A point that is no point.
        assert!(r.engine.weather_at(f64::NAN, 5.0).is_empty());
        // Nothing on: nothing.
        let r = rig();
        publish(&r, A, "gfs", FieldQuantity::WindMps, |_| 1.0);
        assert!(r.engine.weather_at(5.0, 5.0).is_empty());
    }

    #[test]
    fn weather_at_leaves_out_garbage() {
        let r = rig();
        publish(&r, A, "gfs", FieldQuantity::PressureMslPa, |_| 9.0e9);
        publish(&r, A, "gfs", FieldQuantity::WaveHeightM, |_| f32::NAN);
        publish(&r, A, "gfs", FieldQuantity::WindMps, |c| [1.0e6, 0.0][c]);
        publish(&r, A, "gfs", FieldQuantity::CurrentMps, |c| [0.5, 0.5][c]);
        publish(&r, A, "gfs", FieldQuantity::WavePeriodMeanS, |_| 500.0);
        for q in [
            FieldQuantity::PressureMslPa,
            FieldQuantity::WaveHeightM,
            FieldQuantity::WindMps,
            FieldQuantity::CurrentMps,
            FieldQuantity::WavePeriodMeanS,
        ] {
            on(&r, q, A);
        }
        let v = r.engine.weather_at(5.0, 5.0);
        assert_eq!(quantities(&v), vec![FieldQuantity::CurrentMps]);
    }

    #[test]
    fn weather_at_wraps_longitude() {
        let r = rig();
        publish(&r, A, "gfs", FieldQuantity::WindMps, |c| [3.0, 4.0][c]);
        on(&r, FieldQuantity::WindMps, A);
        let here = r.engine.weather_at(5.0, 5.0);
        assert_eq!(here.len(), 1);
        // 365° is 5°: the same point, not "not on Earth".
        assert_eq!(r.engine.weather_at(5.0, 365.0), here);
        assert_eq!(r.engine.weather_at(5.0, -355.0), here);
        // 190° is -170°: off this area, but a point all the same.
        assert!(r.engine.weather_at(5.0, 190.0).is_empty());
    }

    #[test]
    fn weather_at_skips_a_field_that_cannot_be_read() {
        let r = rig();
        publish(&r, A, "gfs", FieldQuantity::PressureMslPa, |_| 101_300.0);
        publish(&r, A, "gfs", FieldQuantity::WaveHeightM, |_| 2.0);
        on(&r, FieldQuantity::PressureMslPa, A);
        on(&r, FieldQuantity::WaveHeightM, A);
        // Damage one field's file before anything reads it: only that
        // field goes missing.
        let cache = r.dir.path().join("data").join("field-cache");
        let mut files: Vec<_> = std::fs::read_dir(&cache)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        assert!(files.len() >= 2, "{files:?}");
        let f = &files[0];
        let bytes = std::fs::metadata(f).unwrap().len();
        std::fs::OpenOptions::new()
            .write(true)
            .open(f)
            .unwrap()
            .set_len(bytes / 2)
            .unwrap();
        let v = r.engine.weather_at(5.0, 5.0);
        assert_eq!(v.len(), 1, "{v:?}");
    }
}
