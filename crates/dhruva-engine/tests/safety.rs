// SPDX-License-Identifier: GPL-3.0-or-later
//! Anchor watch, Boat GPS and MOB are kept in the safety file
//! (`dhruva-safety.sqlite`), never in the main data file.

mod common;

use std::path::{Path, PathBuf};
use std::time::Instant;

use common::{FakeClock, config, fix_at, open, v4_folder};
use dhruva_core::LatLon;
use dhruva_engine::{AnchorState, Engine, MobActive, MobState, OpenHooks, SplitStep};
use rusqlite::{Connection, OptionalExtension};
use tempfile::TempDir;

fn pos() -> LatLon {
    LatLon {
        lat: 15.4,
        lon: 73.8,
    }
}

fn main_path(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("dhruva.sqlite")
}

fn safety_path(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("dhruva-safety.sqlite")
}

fn sidecar(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("mob.json")
}

fn safety_value(dir: &TempDir, key: &str) -> Option<String> {
    Connection::open(safety_path(dir))
        .unwrap()
        .query_row("SELECT value FROM state WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .unwrap()
}

fn main_setting(dir: &TempDir, key: &str) -> Option<String> {
    Connection::open(main_path(dir))
        .unwrap()
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .unwrap()
}

/// A second connection holding the write lock of `path`.
fn lock(path: &Path) -> Connection {
    let c = Connection::open(path).unwrap();
    c.execute_batch("BEGIN IMMEDIATE").unwrap();
    c
}

fn active(s: MobState) -> MobActive {
    match s {
        MobState::Active(a) => a,
        MobState::Inactive => panic!("MOB is not active"),
    }
}

fn setup() -> (TempDir, FakeClock, Engine) {
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    let e = open(config(dir.path(), &clock));
    (dir, clock, e)
}

fn arm(e: &Engine, clock: &FakeClock) {
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(pos(), clock));
    e.arm_anchor(None, 50.0).unwrap();
}

/// The saved MOB JSON of an engine that has pressed MOB `presses` times.
fn mob_json_after(presses: usize) -> String {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    for _ in 0..presses {
        clock.advance(5);
        e.mark_mob();
    }
    drop(e);
    safety_value(&dir, "mob").expect("the MOB was saved")
}

/// The saved anchor JSON of an armed engine.
fn anchor_json() -> String {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    drop(e);
    safety_value(&dir, "anchor").expect("the anchor was saved")
}

#[test]
fn fresh_open_makes_both_files_and_pairs_them() {
    let (dir, _clock, e) = setup();
    drop(e);
    assert!(main_path(&dir).exists());
    assert!(safety_path(&dir).exists());
    let safety = Connection::open(safety_path(&dir)).unwrap();
    let id: String = safety
        .query_row("SELECT value FROM meta WHERE key = 'store_id'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let migrated: Option<String> = safety
        .query_row("SELECT value FROM meta WHERE key = 'migrated'", [], |r| {
            r.get(0)
        })
        .optional()
        .unwrap();
    assert!(migrated.is_some(), "the split ran");
    assert_eq!(main_setting(&dir, "safety_store_id"), Some(id));
    let version: i64 = Connection::open(main_path(&dir))
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 5);
}

#[test]
fn arm_survives_reopen_from_safety_file() {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    assert_eq!(safety_value(&dir, "boat_gps").as_deref(), Some("true"));
    drop(e);
    assert!(safety_value(&dir, "anchor").is_some());
    assert_eq!(main_setting(&dir, "anchor"), None);
    assert_eq!(main_setting(&dir, "boat_gps"), None);
    let e = open(config(dir.path(), &clock));
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    assert_eq!(e.boat_gps(), Some(true));
}

#[test]
fn mob_press_with_main_locked_survives_kill() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    let main_lock = lock(&main_path(&dir));
    // The press also tries to start its track in the main file, which
    // waits 250 ms for the lock until the track queue (a later task) takes
    // that over; so the bound here is a second.
    let t = Instant::now();
    let st = active(e.mark_mob());
    assert!(t.elapsed().as_secs_f64() < 1.0, "the press waited");
    assert_eq!(active(e.mob_state()).save_error, None, "saved at once");
    let id = st.marks[0].id;
    // The kill: the engine goes while main is still locked.
    drop(e);
    assert!(!sidecar(&dir).exists(), "no backup file is written");
    main_lock.execute_batch("ROLLBACK").unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 1);
    assert_eq!(a.marks[0].id, id);
}

#[test]
fn arm_and_boat_gps_on_time_with_main_locked() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    let main_lock = lock(&main_path(&dir));
    let quick = std::time::Duration::from_millis(250);
    let t = Instant::now();
    e.set_boat_gps(true).unwrap();
    assert!(t.elapsed() < quick, "set_boat_gps {:?}", t.elapsed());
    let t = Instant::now();
    e.arm_anchor(None, 50.0).unwrap();
    assert!(t.elapsed() < quick, "arm_anchor {:?}", t.elapsed());
    let t = Instant::now();
    e.disarm_anchor().unwrap();
    assert!(t.elapsed() < quick, "disarm_anchor {:?}", t.elapsed());
    main_lock.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn safety_write_failure_keeps_old_rules() {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    let before = safety_value(&dir, "anchor");
    e.fail_safety_writes(true);
    // A failed Boat GPS save keeps the old answer.
    assert!(e.set_boat_gps(false).is_err());
    assert_eq!(e.boat_gps(), Some(true));
    assert_eq!(safety_value(&dir, "boat_gps").as_deref(), Some("true"));
    // A failed arm leaves the watch as it was.
    assert!(e.arm_anchor(None, 80.0).is_err());
    assert_eq!(e.anchor_config().unwrap().radius_m, 50.0);
    assert!(matches!(e.anchor_state(), AnchorState::Watching { .. }));
    assert_eq!(safety_value(&dir, "anchor"), before);
    // A failed disarm leaves it armed.
    assert!(e.disarm_anchor().is_err());
    assert!(matches!(e.anchor_state(), AnchorState::Watching { .. }));
    assert_eq!(safety_value(&dir, "anchor"), before);
    // A press still starts the MOB, shows the error, and retries.
    let st = e.mark_mob();
    assert!(matches!(st, MobState::Active(_)));
    assert!(active(e.mob_state()).save_error.is_some());
    assert_eq!(safety_value(&dir, "mob"), None);
    e.fail_safety_writes(false);
    clock.advance(10);
    e.tick();
    assert_eq!(active(e.mob_state()).save_error, None);
    assert!(safety_value(&dir, "mob").is_some());
}

#[test]
fn migrates_v4_with_armed_watch_and_mob() {
    let anchor = anchor_json();
    let mob = mob_json_after(1);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), Some(&anchor), Some(&mob));
    let e = open(config(dir.path(), &clock));
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 1);
    drop(e);
    assert_eq!(main_setting(&dir, "anchor"), None);
    assert_eq!(main_setting(&dir, "mob"), None);
    assert_eq!(
        safety_value(&dir, "anchor").as_deref(),
        Some(anchor.as_str())
    );
}

#[test]
fn crash_at_each_split_step_keeps_watch_and_mob() {
    let anchor = anchor_json();
    let mob = mob_json_after(1);
    for step in [SplitStep::KeysCopied, SplitStep::MainTidied] {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        v4_folder(dir.path(), Some(&anchor), Some(&mob));
        let hooks = OpenHooks {
            stop_after: Some(step),
        };
        assert!(
            Engine::open_with_hooks(config(dir.path(), &clock), hooks).is_err(),
            "{step:?}: the open stops"
        );
        let e = open(config(dir.path(), &clock));
        assert!(
            !matches!(e.anchor_state(), AnchorState::Disarmed),
            "{step:?}: watch"
        );
        let a = active(e.mob_state());
        assert_eq!(a.marks.len(), 1, "{step:?}: marks");
        drop(e);
        assert_eq!(main_setting(&dir, "mob"), None, "{step:?}");
    }
}

#[test]
fn old_sidecar_is_restored_then_removed() {
    let older = mob_json_after(1);
    let newer = mob_json_after(2);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), None, Some(&older));
    // First open migrates; its safety file then has the older MOB.
    drop(open(config(dir.path(), &clock)));
    assert_eq!(safety_value(&dir, "mob").as_deref(), Some(older.as_str()));
    // The safety file refuses the `mob` key, as a busy file would.
    let c = Connection::open(safety_path(&dir)).unwrap();
    c.execute_batch(
        "CREATE TRIGGER refuse_mob BEFORE INSERT ON state WHEN NEW.key = 'mob'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    std::fs::write(sidecar(&dir), &newer).unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 2, "the newer backup file wins");
    assert!(a.save_error.is_some(), "not saved yet");
    assert!(sidecar(&dir).exists(), "kept until a save succeeds");
    // Saved on the next try; then the file goes.
    c.execute_batch("DROP TRIGGER refuse_mob").unwrap();
    clock.advance(10);
    e.tick();
    assert_eq!(active(e.mob_state()).save_error, None);
    assert!(!sidecar(&dir).exists());
    assert_eq!(safety_value(&dir, "mob").as_deref(), Some(newer.as_str()));
}

#[test]
fn old_sidecar_is_removed_by_the_open_save() {
    let older = mob_json_after(1);
    let newer = mob_json_after(2);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), None, Some(&older));
    std::fs::write(sidecar(&dir), &newer).unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(active(e.mob_state()).marks.len(), 2);
    assert!(!sidecar(&dir).exists());
    assert_eq!(safety_value(&dir, "mob").as_deref(), Some(newer.as_str()));
}

#[test]
fn bad_old_sidecar_keeps_bad_copy() {
    let mob = mob_json_after(1);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), None, Some(&mob));
    std::fs::write(sidecar(&dir), b"{\"version\": 1, \"mar").unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 1, "the saved MOB is not hidden");
    let why = e.mob_restore_error().expect("the app is told");
    assert!(why.contains("backup file"), "{why}");
    let bad = dir.path().join("data").join("mob.json.bad");
    assert_eq!(
        std::fs::read(bad).unwrap(),
        b"{\"version\": 1, \"mar".to_vec()
    );
    assert!(!sidecar(&dir).exists());
}

#[test]
fn second_engine_sees_disarm() {
    let (dir, clock, a) = setup();
    arm(&a, &clock);
    let b = open(config(dir.path(), &clock));
    assert!(!matches!(b.anchor_state(), AnchorState::Disarmed));
    a.disarm_anchor().unwrap();
    drop(a);
    drop(b);
    assert_eq!(safety_value(&dir, "anchor"), None);
    let c = open(config(dir.path(), &clock));
    assert!(matches!(c.anchor_state(), AnchorState::Disarmed));
}

#[test]
fn failed_clear_of_a_restored_mob_keeps_the_backup_file() {
    let older = mob_json_after(1);
    let newer = mob_json_after(2);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), None, Some(&older));
    drop(open(config(dir.path(), &clock)));
    // The safety file refuses the `mob` key at the next open, so the
    // restored MOB (newer, from the backup file) is only in memory.
    let c = Connection::open(safety_path(&dir)).unwrap();
    c.execute_batch(
        "CREATE TRIGGER refuse_mob BEFORE INSERT ON state WHEN NEW.key = 'mob'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    std::fs::write(sidecar(&dir), &newer).unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(active(e.mob_state()).marks.len(), 2);
    // The clear cannot save it first: it fails and leaves the file alone.
    assert!(e.clear_mob().is_err());
    assert!(sidecar(&dir).exists(), "the only copy stays");
    assert!(matches!(e.mob_state(), MobState::Active(_)));
    // A kill now must bring back the newer MOB.
    drop(e);
    c.execute_batch("DROP TRIGGER refuse_mob").unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(active(e.mob_state()).marks.len(), 2, "newer marks are back");
}

#[test]
fn unreadable_copy_and_new_mob_land_together_or_not_at_all() {
    let (dir, clock, e) = setup();
    drop(e);
    let junk = "{not json";
    let c = Connection::open(safety_path(&dir)).unwrap();
    c.execute("INSERT INTO state (key, value) VALUES ('mob', ?1)", [junk])
        .unwrap();
    // The copy fails at open; then only the new MOB's write is refused.
    c.execute_batch(
        "CREATE TRIGGER no_copy BEFORE INSERT ON state WHEN NEW.key LIKE 'mob_unreadable%'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;
         CREATE TRIGGER no_mob BEFORE INSERT ON state WHEN NEW.key = 'mob'
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    let e = open(config(dir.path(), &clock));
    assert!(e.mob_restore_error().is_some());
    c.execute_batch("DROP TRIGGER no_copy").unwrap();
    e.push_fix(fix_at(pos(), &clock));
    e.mark_mob();
    assert!(active(e.mob_state()).save_error.is_some());
    assert_eq!(
        safety_value(&dir, "mob_unreadable"),
        None,
        "the copy did not land alone"
    );
    assert_eq!(safety_value(&dir, "mob").as_deref(), Some(junk));
    // A kill now: the junk is still there, so the restart sounds StateLost.
    // Without the refusal both land at the retry.
    c.execute_batch("DROP TRIGGER no_mob").unwrap();
    clock.advance(10);
    e.tick();
    assert_eq!(active(e.mob_state()).save_error, None);
    assert_eq!(safety_value(&dir, "mob_unreadable").as_deref(), Some(junk));
    assert_ne!(safety_value(&dir, "mob").as_deref(), Some(junk));
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(active(e.mob_state()).marks.len(), 1, "the new MOB is back");
}
