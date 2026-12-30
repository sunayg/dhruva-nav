// SPDX-License-Identifier: GPL-3.0-or-later
//! Anchor watch, Boat GPS and MOB are kept in the safety file
//! (`dhruva-safety.sqlite`), never in the main data file.

mod common;

#[path = "../../dhruva-charts/tests/support/bsb_writer.rs"]
mod bsb_writer;

use std::path::{Path, PathBuf};
use std::time::Instant;

use common::{FakeClock, config, drain, fix_at, open, v4_folder};
use dhruva_core::LatLon;
use dhruva_engine::{
    AnchorState, DataStoreCause, Engine, EngineError, EngineEvent, MobActive, MobState, OpenHooks,
    SplitStep,
};
use dhruva_s52::{DisplayCategory, S52Settings};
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

/// The saved MOB JSON after one press and after a second press of the same
/// MOB (the marks share ids, as an old and a newer copy do).
fn mob_json_pair() -> (String, String) {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    clock.advance(5);
    e.mark_mob();
    let older = safety_value(&dir, "mob").expect("the MOB was saved");
    clock.advance(5);
    e.mark_mob();
    let newer = safety_value(&dir, "mob").expect("the MOB was saved");
    (older, newer)
}

/// How a safety call is checked while main is busy.
///
/// CI counts (`Count`): the call takes no way to main, neither the `data`
/// lock nor the second connection (`aux`), so main's waits cannot reach it
/// (a wait on main costs 5 s, a wait for a writer 250 ms or more), and no
/// clock decides. The hand-run `--release` perf
/// tests also hold each call to 250 ms (`Strict`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    Count,
    Strict,
}

/// A hang guard, for the few checks that can only be made with a clock (a
/// drop or an open that waits on a locked main). It is below main's 5 s
/// busy wait and well above what a loaded machine needs (about 1 s).
const HANG_GUARD: std::time::Duration = std::time::Duration::from_millis(4_000);

/// "On time" for a safety call (spec §8).
const ON_TIME: std::time::Duration = std::time::Duration::from_millis(250);

/// Run a safety call and check it as `check` says.
fn on_time<T>(check: Check, what: &str, f: impl FnOnce() -> T) -> T {
    let ways = Engine::main_ways_on_this_thread();
    let t = Instant::now();
    let r = f();
    assert_eq!(
        Engine::main_ways_on_this_thread(),
        ways,
        "{what} took a way to main (the data lock or aux)"
    );
    if check == Check::Strict {
        assert!(t.elapsed() < ON_TIME, "{what} took {:?}", t.elapsed());
    }
    r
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

fn mob_press_with_main_locked_survives_kill_body(check: Check) {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    let main_lock = lock(&main_path(&dir));
    let st = active(on_time(check, "the press", || e.mark_mob()));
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
fn mob_press_with_main_locked_survives_kill() {
    mob_press_with_main_locked_survives_kill_body(Check::Count);
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_mob_press_with_main_locked_on_time() {
    mob_press_with_main_locked_survives_kill_body(Check::Strict);
}

fn arm_and_boat_gps_on_time_with_main_locked_body(check: Check) {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    let main_lock = lock(&main_path(&dir));
    on_time(check, "set_boat_gps", || e.set_boat_gps(true).unwrap());
    on_time(check, "arm_anchor", || e.arm_anchor(None, 50.0).unwrap());
    on_time(check, "disarm_anchor", || e.disarm_anchor().unwrap());
    main_lock.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn arm_and_boat_gps_on_time_with_main_locked() {
    arm_and_boat_gps_on_time_with_main_locked_body(Check::Count);
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_arm_and_boat_gps_on_time_with_main_locked() {
    arm_and_boat_gps_on_time_with_main_locked_body(Check::Strict);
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
            ..OpenHooks::default()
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
    let (older, newer) = mob_json_pair();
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
    let (older, newer) = mob_json_pair();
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
    let (older, newer) = mob_json_pair();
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
    assert!(e.clear_mob(0).is_err());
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

// Task 4: the main file is out of the `core` lock.

/// Wait until some thread holds the `data` lock, as a call waiting on a
/// locked main does. Only a hang reaches the guard.
fn wait_for_data_lock_held(e: &Engine) {
    common::timing::wait_until("the data lock", || e.data_lock_held());
}

fn safety_calls_on_time_while_main_locked_body(check: Check) {
    use common::timing::{Ticker, live_fix, real_clock_engine};
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let here = pos();
    // Set up before the lock: Boat GPS and a fix.
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here));
    let ticker = (check == Check::Strict).then(|| Ticker::start(&e));
    // Main stays locked for the whole run (and well past it).
    let main_lock = lock(&main_path(&dir));
    // A chart setting waits on main (5 s) all the while, holding the `data`
    // lock: it must not hold anything the safety calls need.
    let contender = {
        let e = e.clone();
        std::thread::spawn(move || e.set_chart_detail(1))
    };
    wait_for_data_lock_held(&e);
    // The contender waits on main holding `data`, never `core`.
    assert!(!e.core_held(), "the call waiting on main holds core");
    on_time(check, "set_boat_gps", || e.set_boat_gps(true).unwrap());
    on_time(check, "push_fix", || e.push_fix(live_fix(here)));
    on_time(check, "arm_anchor", || e.arm_anchor(None, 50.0).unwrap());
    let st = on_time(check, "mark_mob", || e.mark_mob());
    let id = active(st).marks[0].id;
    on_time(check, "move_mob_mark", || {
        e.move_mob_mark(id, here).unwrap()
    });
    on_time(check, "undo_mob_move", || e.undo_mob_move(id).unwrap());
    on_time(check, "set_mob_target", || e.set_mob_target(id).unwrap());
    on_time(check, "silence_mob", e_silence(&e));
    on_time(check, "deactivate_route", || e.deactivate_route());
    on_time(check, "disarm_anchor", || e.disarm_anchor().unwrap());
    on_time(check, "tick", || e.tick());
    if check == Check::Strict {
        // Keep main locked for 5 s in all, fixes arriving all the while. The
        // 50 ms is the beat of the test's own clock, not a wait for a job.
        let until = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < until {
            on_time(check, "push_fix", || e.push_fix(live_fix(here)));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    } else {
        for _ in 0..100 {
            on_time(check, "push_fix", || e.push_fix(live_fix(here)));
        }
    }
    let ticks = ticker.map(Ticker::finish);
    main_lock.execute_batch("ROLLBACK").unwrap();
    let _ = contender.join().unwrap();
    if let Some((worst, ticks)) = ticks {
        assert!(ticks >= 20, "only {ticks} ticks ran in 5 s");
        // A gap between ticks is the 100 ms beat plus the tick itself.
        assert!(
            worst.as_secs_f64() + 0.1 < 1.2,
            "a tick took {worst:?} with main locked"
        );
    }
}

#[test]
fn safety_calls_on_time_while_main_locked_5s() {
    safety_calls_on_time_while_main_locked_body(Check::Count);
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_safety_calls_on_time_while_main_locked_5s() {
    safety_calls_on_time_while_main_locked_body(Check::Strict);
}

fn e_silence(e: &Engine) -> impl FnOnce() + '_ {
    move || e.silence_mob()
}

/// While a call waits on the locked main, ticks run on this thread and
/// never take `data`, nor find `core` held by the waiting call. Counted,
/// not timed. `waiting` says the call is still waiting; `finish` lets main
/// go and joins the call.
fn ticks_never_wait_on_main(
    e: &Engine,
    main_lock: &Connection,
    waiting: &dyn Fn() -> bool,
    finish: Box<dyn FnOnce() + '_>,
) {
    common::timing::wait_until("the wait on main", waiting);
    assert!(!e.core_held(), "the waiting call holds core");
    let before = Engine::main_ways_on_this_thread();
    for _ in 0..50 {
        e.tick();
    }
    assert_eq!(
        Engine::main_ways_on_this_thread(),
        before,
        "a tick took a way to main"
    );
    assert!(waiting(), "main was still locked for the ticks");
    main_lock.execute_batch("ROLLBACK").unwrap();
    finish();
}

#[test]
fn chart_setting_while_main_locked_does_not_take_data_in_tick() {
    use common::timing::real_clock_engine;
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let main_lock = lock(&main_path(&dir));
    // Waits for main's 5 s busy timeout, holding `data`.
    let setter = {
        let e = e.clone();
        std::thread::spawn(move || e.set_chart_detail(2))
    };
    ticks_never_wait_on_main(
        &e,
        &main_lock,
        &|| e.data_lock_held(),
        Box::new(|| {
            let _ = setter.join().unwrap();
        }),
    );
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_chart_setting_while_main_locked_does_not_block_tick() {
    use common::timing::{Ticker, real_clock_engine};
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let ticker = Ticker::start(&e);
    let main_lock = lock(&main_path(&dir));
    // Waits for main's 5 s busy timeout, then fails.
    let setter = {
        let e = e.clone();
        std::thread::spawn(move || e.set_chart_detail(2))
    };
    assert!(
        setter.join().unwrap().is_err(),
        "the setting cannot be saved while main is locked"
    );
    let (worst, ticks) = ticker.finish();
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(ticks >= 20, "only {ticks} ticks ran in 5 s");
    assert!(
        worst.as_secs_f64() + 0.1 < 1.2,
        "a tick took {worst:?} while a chart setting waited for main"
    );
}

#[test]
fn delete_recording_track_while_main_locked_does_not_take_data_in_tick() {
    use common::timing::real_clock_engine;
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let id = e.start_track("T").unwrap();
    let main_lock = lock(&main_path(&dir));
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let deleter = {
        let e = e.clone();
        let done = done.clone();
        std::thread::spawn(move || {
            let r = e.delete_track(id);
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            r
        })
    };
    // The delete's first write waits on main (5 s) holding `aux`: wait for
    // that, not merely for the call to be unfinished.
    ticks_never_wait_on_main(
        &e,
        &main_lock,
        &|| e.aux_held() && !done.load(std::sync::atomic::Ordering::SeqCst),
        Box::new(|| {
            let _ = deleter.join().unwrap();
        }),
    );
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_delete_recording_track_while_main_locked_does_not_block_tick() {
    use common::timing::{Ticker, real_clock_engine};
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let id = e.start_track("T").unwrap();
    let ticker = Ticker::start(&e);
    let main_lock = lock(&main_path(&dir));
    let deleter = {
        let e = e.clone();
        std::thread::spawn(move || e.delete_track(id))
    };
    assert!(deleter.join().unwrap().is_err(), "main is locked");
    let (worst, ticks) = ticker.finish();
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(ticks >= 20, "only {ticks} ticks ran in 5 s");
    assert!(
        worst.as_secs_f64() + 0.1 < 1.2,
        "a tick took {worst:?} while delete_track waited for main"
    );
    assert_eq!(
        e.recording_track(),
        Some(id),
        "a failed delete keeps recording"
    );
}

// Task 5: track points reach main through a queue, off the `core` lock.

const STEP_15M_DEG: f64 = 1.35e-4;

fn point_count(dir: &TempDir, track: uuid::Uuid) -> i64 {
    Connection::open(main_path(dir))
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM track_points2 WHERE track_id = ?1",
            [track.to_string()],
            |r| r.get(0),
        )
        .unwrap()
}

fn mob_track_points_reach_main_after_lock_body(check: Check) {
    let (dir, clock, e) = setup();
    // The writer's first try fails inside the lock; it tries again soon.
    e.set_track_retry(std::time::Duration::from_millis(100));
    e.push_fix(fix_at(pos(), &clock));
    let main_lock = lock(&main_path(&dir));
    on_time(check, "mark_mob", || e.mark_mob());
    let track = e.recording_track().expect("the press starts a track");
    for i in 0..30 {
        clock.advance(1);
        let p = LatLon {
            lat: pos().lat + f64::from(i) * STEP_15M_DEG,
            lon: pos().lon,
        };
        on_time(check, "push_fix", || e.push_fix(fix_at(p, &clock)));
    }
    // Main stays locked well past the writer's own wait for it. The 50 ms
    // is the test's beat, not a wait for a job.
    let until = Instant::now() + std::time::Duration::from_millis(1_500);
    while Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(point_count(&dir, track), 0, "nothing got past the lock");
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    let t = e.get_track(track).unwrap();
    assert_eq!(t.points.len(), 30);
    assert!(
        t.points.windows(2).all(|w| w[0].pos.lat < w[1].pos.lat),
        "in order"
    );
}

#[test]
fn mob_track_points_reach_main_after_lock() {
    mob_track_points_reach_main_after_lock_body(Check::Count);
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_mob_track_points_reach_main_after_lock() {
    mob_track_points_reach_main_after_lock_body(Check::Strict);
}

#[test]
fn mob_survives_kill_with_main_locked_and_full_queue() {
    let (dir, clock, e) = setup();
    e.set_track_queue_max(50);
    e.push_fix(fix_at(pos(), &clock));
    let main_lock = lock(&main_path(&dir));
    let id = active(e.mark_mob()).marks[0].id;
    for i in 0..100 {
        clock.advance(1);
        let p = LatLon {
            lat: pos().lat + f64::from(i) * STEP_15M_DEG,
            lon: pos().lon,
        };
        e.push_fix(fix_at(p, &clock));
    }
    assert!(
        e.track_points_dropped() >= 50,
        "{}",
        e.track_points_dropped()
    );
    assert_eq!(active(e.mob_state()).save_error, None, "saved at once");
    // The kill: the engine goes with the queue still full and main locked.
    // The writer drains for a second at most.
    // Not a timing check: a hang guard. Drop waits for the writer a second
    // at most; a drop that waited on the locked main (5 s a write) or never
    // ended is what this catches.
    let _one = common::timing::one_timing_test_at_a_time();
    let t = Instant::now();
    drop(e);
    assert!(
        t.elapsed() < HANG_GUARD,
        "drop took {:?}, it must not wait on main",
        t.elapsed()
    );
    main_lock.execute_batch("ROLLBACK").unwrap();
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert_eq!(a.marks[0].id, id);
    // Only queued points are lost; the restored MOB records a new track.
    assert!(e.recording_track().is_some());
}

#[test]
fn start_track_loses_to_a_mob_track_started_meanwhile() {
    use common::timing::real_clock_engine;
    use std::sync::mpsc;
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    e.push_fix(common::timing::live_fix(pos()));
    let (in_pause_tx, in_pause_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let go_rx = std::sync::Mutex::new(go_rx);
    e.set_start_track_pause(Some(std::sync::Arc::new(move || {
        in_pause_tx.send(()).unwrap();
        go_rx.lock().unwrap().recv().unwrap();
    })));
    let user = {
        let e = e.clone();
        std::thread::spawn(move || e.start_track("Mine"))
    };
    // The user's track row exists; the press comes before `core` is taken.
    in_pause_rx.recv().unwrap();
    e.mark_mob();
    let mob_track = e.recording_track().expect("the press starts a track");
    go_tx.send(()).unwrap();
    assert!(user.join().unwrap().is_err(), "the MOB track wins");
    assert_eq!(e.recording_track(), Some(mob_track));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    // The file agrees with memory, and no empty track of the user's is left.
    assert_eq!(
        main_setting(&dir, "recording_track"),
        Some(mob_track.to_string())
    );
    let list = e.list_tracks().unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].id, mob_track);
}

/// The slow calls of the lock rule: with main locked, nothing under `core`
/// may wait on it.
fn core_never_waits_on_main_body(check: Check) {
    let (dir, clock, e) = setup();
    e.set_track_retry(std::time::Duration::from_millis(100));
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    let track = e.start_track("T").unwrap();
    let route = dhruva_engine::Route {
        id: uuid::Uuid::new_v4(),
        name: "R".into(),
        points: (0..2)
            .map(|i| dhruva_engine::Waypoint {
                id: uuid::Uuid::new_v4(),
                name: format!("W{i}"),
                pos: LatLon {
                    lat: pos().lat + f64::from(i) * 0.1,
                    lon: pos().lon,
                },
                sym: None,
                note: None,
                created: None,
                eta: None,
            })
            .collect(),
    };
    e.save_route(&route).unwrap();
    e.activate_route(route.id).unwrap();
    let main_lock = lock(&main_path(&dir));
    let fix_step = |i: i32| {
        clock.advance(1);
        let p = LatLon {
            lat: pos().lat + f64::from(i) * STEP_15M_DEG,
            lon: pos().lon,
        };
        on_time(check, "push_fix", || e.push_fix(fix_at(p, &clock)));
        on_time(check, "tick", || e.tick());
    };
    // Following and recording.
    for i in 0..30 {
        fix_step(i);
    }
    // An active MOB (it suspends the route) and its track.
    on_time(check, "mark_mob", || e.mark_mob());
    for i in 30..60 {
        fix_step(i);
    }
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    assert!(e.get_track(track).unwrap().points.len() >= 30);
}

#[test]
fn core_never_waits_on_main() {
    core_never_waits_on_main_body(Check::Count);
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_core_never_waits_on_main() {
    core_never_waits_on_main_body(Check::Strict);
}

/// Import a big GPX track while a track records and the tick runs: every
/// safety call is on time (checked as `check` says) and every recorded point reaches main.
fn import_with_recording(points: usize, check: Check) {
    use common::timing::{
        Ticker, live_fix, one_timing_test_at_a_time, real_clock_engine, wait_for_rows,
        write_big_track,
    };
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let file = dir.path().join("big.gpx");
    write_big_track(&file, points);
    let here = pos();
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here));
    e.set_track_retry(std::time::Duration::from_millis(100));
    let rec = e.start_track("Recording").unwrap();
    let ticker = Ticker::start(&e);
    let imp = {
        let (e, f) = (e.clone(), file.clone());
        std::thread::spawn(move || {
            let sel = dhruva_engine::GpxSelection {
                tracks: vec![0],
                ..Default::default()
            };
            e.gpx_import(&f, &sel).unwrap();
        })
    };
    wait_for_rows(&e, 6_000, &imp);
    assert!(!imp.is_finished(), "the import ended before the test began");
    let mut fixes = 0;
    on_time(check, "set_boat_gps", || e.set_boat_gps(true).unwrap());
    on_time(check, "arm_anchor", || e.arm_anchor(None, 50.0).unwrap());
    let st = on_time(check, "mark_mob", || e.mark_mob());
    let id = active(st).marks[0].id;
    on_time(check, "move_mob_mark", || {
        e.move_mob_mark(id, here).unwrap()
    });
    on_time(check, "undo_mob_move", || e.undo_mob_move(id).unwrap());
    on_time(check, "set_mob_target", || e.set_mob_target(id).unwrap());
    on_time(check, "silence_mob", e_silence(&e));
    on_time(check, "deactivate_route", || e.deactivate_route());
    on_time(check, "disarm_anchor", || e.disarm_anchor().unwrap());
    while !imp.is_finished() && fixes < 200 {
        let p = LatLon {
            lat: here.lat + f64::from(fixes + 1) * STEP_15M_DEG,
            lon: here.lon,
        };
        on_time(check, "push_fix", || e.push_fix(live_fix(p)));
        fixes += 1;
    }
    imp.join().unwrap();
    let (worst, ticks) = ticker.finish();
    if check == Check::Strict {
        assert!(ticks >= 3, "only {ticks} ticks ran");
        assert!(worst < ON_TIME, "a tick took {worst:?}");
    }
    assert!(fixes > 0, "no fix arrived during the import");
    // Every recorded point is in main: one per fix.
    assert!(e.flush_tracks(std::time::Duration::from_secs(60)));
    let t = e.get_track(rec).unwrap();
    assert_eq!(t.points.len(), fixes as usize);
}

#[test]
fn realistic_import_with_recording_keeps_safety_on_time() {
    import_with_recording(100_000, Check::Count);
}

#[test]
#[ignore = "speed test: run by hand with --release"]
fn perf_two_million_point_import_safety_on_time() {
    import_with_recording(2_000_000, Check::Strict);
}

// Task 6: MOB clear and route delete across the two files.

/// Two marks (the second 5 s after the first), with a fix for the position.
fn mob_with_marks(e: &Engine, clock: &FakeClock, n: usize) -> Vec<uuid::Uuid> {
    e.push_fix(fix_at(pos(), clock));
    for _ in 0..n {
        clock.advance(5);
        e.mark_mob();
    }
    active(e.mob_state()).marks.iter().map(|m| m.id).collect()
}

fn waypoint_ids(e: &Engine) -> Vec<uuid::Uuid> {
    e.list_waypoints().unwrap().iter().map(|w| w.id).collect()
}

/// Make the next `clear_mob` or `delete_route` stop where it would wait on
/// main (holding the `data` lock). Returns the receiver that says it is
/// there and the sender that lets it go.
fn park_in_main(e: &Engine) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (in_tx, in_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let (in_tx, go_rx) = (std::sync::Mutex::new(in_tx), std::sync::Mutex::new(go_rx));
    e.set_main_pause(Some(std::sync::Arc::new(move || {
        in_tx.lock().unwrap().send(()).unwrap();
        // A closed channel (the test ended) also lets it go.
        let _ = go_rx.lock().unwrap().recv();
    })));
    (in_rx, go_tx)
}

#[test]
fn clear_with_main_locked_fails_and_mob_stays() {
    let (dir, clock, e) = setup();
    mob_with_marks(&e, &clock, 1);
    let main_lock = lock(&main_path(&dir));
    let (there, go) = park_in_main(&e);
    std::thread::scope(|s| {
        let clear = s.spawn(|| e.clear_mob(0));
        // The clear is where it waits for main: `core` is not held.
        there.recv().unwrap();
        assert!(e.data_lock_held(), "the clear is in main's section");
        assert!(
            !e.core_held(),
            "core is held while the clear waits for main"
        );
        assert!(matches!(e.mob_state(), MobState::Active(_)));
        go.send(()).unwrap();
        assert!(clear.join().unwrap().is_err(), "main is locked");
    });
    e.set_main_pause(None);
    assert!(matches!(e.mob_state(), MobState::Active(_)));
    assert!(
        safety_value(&dir, "mob").is_some(),
        "the MOB is still saved"
    );
    // Unlocked: the clear works and the mark is in main.
    main_lock.execute_batch("ROLLBACK").unwrap();
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved.len(), 1);
    assert_eq!(e.mob_state(), MobState::Inactive);
    assert_eq!(safety_value(&dir, "mob"), None);
    assert_eq!(waypoint_ids(&e), report.saved);
}

/// A hook that runs `after` the first time the clear reaches it only.
fn pause_once(e: &Engine, paused: std::sync::mpsc::Sender<()>, go: std::sync::mpsc::Receiver<()>) {
    let fired = std::sync::atomic::AtomicBool::new(false);
    let go = std::sync::Mutex::new(go);
    let paused = std::sync::Mutex::new(paused);
    e.pause_clear_after_waypoints(Some(std::sync::Arc::new(move || {
        if !fired.swap(true, std::sync::atomic::Ordering::SeqCst) {
            paused.lock().unwrap().send(()).unwrap();
            go.lock().unwrap().recv().unwrap();
        }
    })));
}

#[test]
fn crash_between_waypoints_and_mob_delete_no_duplicates() {
    let (dir, clock, e) = setup();
    let ids = mob_with_marks(&e, &clock, 2);
    let (paused_tx, paused_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    // The hook pauses, then "crashes": the clear never goes on.
    let go_rx = std::sync::Mutex::new(go_rx);
    let paused_tx = std::sync::Mutex::new(paused_tx);
    e.pause_clear_after_waypoints(Some(std::sync::Arc::new(move || {
        paused_tx.lock().unwrap().send(()).unwrap();
        go_rx.lock().unwrap().recv().unwrap();
        std::panic::resume_unwind(Box::new("crash"));
    })));
    std::thread::scope(|s| {
        let clear = s.spawn(|| e.clear_mob(0));
        paused_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the clear reached the pause");
        // The marks are in main and the MOB is still in the safety file.
        assert_eq!(waypoint_ids(&e).len(), 2);
        assert!(safety_value(&dir, "mob").is_some());
        go_tx.send(()).unwrap();
        assert!(clear.join().is_err(), "the clear crashed");
    });
    e.pause_clear_after_waypoints(None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(active(e.mob_state()).marks.len(), 2, "the MOB is back");
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved.len(), 2);
    let mut got = waypoint_ids(&e);
    got.sort();
    let mut want = ids;
    want.sort();
    assert_eq!(got, want, "each mark once");
}

#[test]
fn press_during_clear_stops_it() {
    let (dir, clock, e) = setup();
    let first = mob_with_marks(&e, &clock, 1);
    let (paused_tx, paused_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    pause_once(&e, paused_tx, go_rx);
    let result = std::thread::scope(|s| {
        let clear = s.spawn(|| e.clear_mob(0));
        paused_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the clear reached the pause");
        // The press arrives while Clear waits on main.
        clock.advance(5);
        e.mark_mob();
        go_tx.send(()).unwrap();
        clear.join().unwrap()
    });
    // A press after Clear is a newer emergency: it is never cleared.
    assert!(
        matches!(
            result,
            Err(dhruva_engine::EngineError::InvalidInput(ref m))
                if m == "The MOB changed during Clear; try again"
        ),
        "got {result:?}"
    );
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 2);
    assert!(a.sounding, "still alarming");
    // Both marks are in the safety file.
    let saved = safety_value(&dir, "mob").expect("the MOB is still saved");
    for m in &a.marks {
        assert!(saved.contains(&m.id.to_string()), "mark {} saved", m.id);
    }
    assert_eq!(waypoint_ids(&e), first, "the first mark was already saved");
    // A later clear saves both, once each.
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.saved.len(), 2);
    let mut got = waypoint_ids(&e);
    got.sort();
    let mut want = report.saved.clone();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(e.mob_state(), MobState::Inactive);
}

#[test]
fn silence_during_clear_restarts_it() {
    let (dir, clock, e) = setup();
    mob_with_marks(&e, &clock, 1);
    let (paused_tx, paused_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    pause_once(&e, paused_tx, go_rx);
    let report = std::thread::scope(|s| {
        let clear = s.spawn(|| e.clear_mob(0));
        paused_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the clear reached the pause");
        e.silence_mob();
        go_tx.send(()).unwrap();
        clear.join().unwrap()
    })
    .unwrap();
    assert_eq!(report.saved.len(), 1);
    assert_eq!(e.mob_state(), MobState::Inactive);
    assert_eq!(safety_value(&dir, "mob"), None);
}

#[test]
fn clear_does_not_rewind_fix_times_after_waiting() {
    let (_dir, clock, e) = setup();
    mob_with_marks(&e, &clock, 1);
    let (paused_tx, paused_rx) = std::sync::mpsc::channel();
    let (go_tx, go_rx) = std::sync::mpsc::channel();
    pause_once(&e, paused_tx, go_rx);
    std::thread::scope(|s| {
        let clear = s.spawn(|| e.clear_mob(0));
        paused_rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the clear reached the pause");
        // Time passes while the clear waits for main; a new fix comes.
        clock.advance(20);
        e.push_fix(fix_at(pos(), &clock));
        go_tx.send(()).unwrap();
        clear.join().unwrap().unwrap();
    });
    // 15 s after that fix it is fresh. A rewound receive time (35 s)
    // would make it stale and leave the new mark's position pending.
    clock.advance(15);
    let a = active(e.mark_mob());
    assert!(a.marks[0].pos.is_some(), "the fix was still fresh");
}

#[test]
fn clear_with_nothing_to_save_does_not_need_main() {
    let (dir, clock, e) = setup();
    // No fix at all: the mark has no position and is skipped.
    clock.advance(5);
    e.mark_mob();
    let main_lock = lock(&main_path(&dir));
    let report = on_time(Check::Count, "clear_mob", || e.clear_mob(0).unwrap());
    assert!(report.saved.is_empty());
    assert_eq!(report.skipped, vec![1]);
    assert_eq!(e.mob_state(), MobState::Inactive);
    main_lock.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn clear_gives_up_after_three_restarts() {
    let (dir, clock, e) = setup();
    mob_with_marks(&e, &clock, 1);
    // Every pass is interrupted by a change: the third try fails.
    let (paused_tx, paused_rx) = std::sync::mpsc::channel::<()>();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let paused_tx = std::sync::Mutex::new(paused_tx);
    let go_rx = std::sync::Mutex::new(go_rx);
    e.pause_clear_after_waypoints(Some(std::sync::Arc::new(move || {
        paused_tx.lock().unwrap().send(()).unwrap();
        go_rx.lock().unwrap().recv().unwrap();
    })));
    let result = std::thread::scope(|s| {
        let clear = s.spawn(|| e.clear_mob(0));
        for _ in 0..3 {
            paused_rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the clear reached the pause");
            e.silence_mob();
            go_tx.send(()).unwrap();
        }
        clear.join().unwrap()
    });
    assert!(
        matches!(
            result,
            Err(dhruva_engine::EngineError::InvalidInput(ref m))
                if m == "The MOB changed during Clear; try again"
        ),
        "got {result:?}"
    );
    assert!(matches!(e.mob_state(), MobState::Active(_)));
    assert!(safety_value(&dir, "mob").is_some());
    // Without a press the next Clear works.
    e.pause_clear_after_waypoints(None);
    assert_eq!(e.clear_mob(0).unwrap().saved.len(), 1);
}

fn route_of(name: &str) -> dhruva_engine::Route {
    let wp = |n: &str, lat: f64| dhruva_engine::Waypoint {
        id: uuid::Uuid::new_v4(),
        name: n.into(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    dhruva_engine::Route {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        points: vec![wp("A", 15.5), wp("B", 15.6)],
    }
}

#[test]
fn delete_followed_route_crash_leaves_route_and_no_follow() {
    let (dir, clock, e) = setup();
    let r = route_of("Harbour run");
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    // The copy is really in the safety file before the delete.
    assert!(safety_value(&dir, "follow").is_some());
    e.stop_route_delete_after_follow(true);
    assert!(e.delete_route(r.id).is_err());
    // Following stopped first, the route is still there.
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.get_route(r.id).unwrap().id, r.id);
    assert_eq!(safety_value(&dir, "follow"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.get_route(r.id).unwrap().id, r.id);
    assert_eq!(e.active_route_id(), None);
}

#[test]
fn delete_route_with_main_locked_does_not_block_core() {
    let (dir, clock, e) = setup();
    let r = route_of("Harbour run");
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    let main_lock = lock(&main_path(&dir));
    let (there, go) = park_in_main(&e);
    std::thread::scope(|s| {
        let del = s.spawn(|| e.delete_route(r.id));
        there.recv().unwrap();
        assert!(e.data_lock_held(), "the delete is in main's section");
        assert!(
            !e.core_held(),
            "core is held while the delete waits for main"
        );
        assert!(matches!(e.mob_state(), MobState::Inactive));
        go.send(()).unwrap();
        assert!(del.join().unwrap().is_err(), "main is locked");
    });
    e.set_main_pause(None);
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert_eq!(e.get_route(r.id).unwrap().id, r.id, "the route is kept");
}

// Route following survives a restart.

/// A route of three points, 6 nm apart, going north from `pos()`.
fn trip(name: &str) -> dhruva_engine::Route {
    let wp = |n: &str, lat: f64| dhruva_engine::Waypoint {
        id: uuid::Uuid::new_v4(),
        name: n.into(),
        pos: LatLon { lat, lon: 73.8 },
        sym: None,
        note: None,
        created: None,
        eta: None,
    };
    dhruva_engine::Route {
        id: uuid::Uuid::new_v4(),
        name: name.into(),
        points: vec![wp("A", 15.5), wp("B", 15.6), wp("C", 15.7)],
    }
}

fn at(lat: f64) -> LatLon {
    LatLon { lat, lon: 73.8 }
}

/// A route followed and already at its second leg (next point B).
fn following_leg_one() -> (TempDir, FakeClock, Engine, dhruva_engine::Route) {
    let (dir, clock, e) = setup();
    let r = trip("Harbour run");
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    e.push_fix(fix_at(at(15.5), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 1);
    (dir, clock, e, r)
}

#[test]
fn follow_resumes_after_reopen_at_same_leg() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), Some(r.id));
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Following Harbour run (restored)")
    );
    // A fresh follower would aim at A again.
    e.push_fix(fix_at(at(15.55), &clock));
    let st = e.follow_status().unwrap();
    assert_eq!((st.next_index, st.next_name.as_str()), (1, "B"));
    assert!(!st.finished);
}

#[test]
fn restored_follow_keeps_leg_after_clock_step() {
    let (dir, clock, e, _r) = following_leg_one();
    drop(e);
    let e = open(config(dir.path(), &clock));
    let t = clock.now();
    clock.set(t - chrono::Duration::hours(1));
    e.push_fix(fix_at(at(15.52), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 1);
    clock.set(t + chrono::Duration::hours(2));
    e.push_fix(fix_at(at(15.55), &clock));
    let st = e.follow_status().unwrap();
    assert_eq!(st.next_index, 1);
    assert!(!st.finished);
    // It still goes on when the boat gets there.
    e.push_fix(fix_at(at(15.6), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 2);
}

#[test]
fn suspended_route_survives_restart_and_resumes_after_clear() {
    let (dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    assert_eq!(e.active_route_id(), None);
    assert_eq!(safety_value(&dir, "follow"), None);
    assert!(safety_value(&dir, "follow_suspended").is_some());
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(
        active(e.mob_state()).suspended_route.as_deref(),
        Some("Harbour run")
    );
    let report = e.clear_mob(0).unwrap();
    assert_eq!(report.resume_route.map(|(id, _)| id), Some(r.id));
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route_id(), Some(r.id));
    assert_eq!(safety_value(&dir, "follow_suspended"), None);
    assert!(safety_value(&dir, "follow").is_some());
    // Still on the second leg.
    e.push_fix(fix_at(at(15.55), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 1);
}

#[test]
fn discarding_the_suspended_route_forgets_it_for_good() {
    let (dir, clock, e, _r) = following_leg_one();
    e.mark_mob();
    e.clear_mob(0).unwrap();
    e.discard_suspended_route();
    assert_eq!(safety_value(&dir, "follow_suspended"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
}

#[test]
fn mob_with_a_left_over_follow_treats_it_as_suspended() {
    // The move to `follow_suspended` did not reach the file.
    let (dir, clock, e, _r) = following_leg_one();
    e.mark_mob();
    drop(e);
    let saved = safety_value(&dir, "follow_suspended").unwrap();
    let c = Connection::open(safety_path(&dir)).unwrap();
    c.execute("DELETE FROM state WHERE key = 'follow_suspended'", [])
        .unwrap();
    c.execute(
        "INSERT INTO state (key, value) VALUES ('follow', ?1)",
        [&saved],
    )
    .unwrap();
    drop(c);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None, "not followed during a MOB");
    assert_eq!(
        active(e.mob_state()).suspended_route.as_deref(),
        Some("Harbour run")
    );
}

#[test]
fn deleted_route_followed_from_copy_with_note() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let c = Connection::open(main_path(&dir)).unwrap();
    c.execute("DELETE FROM route_points", []).unwrap();
    c.execute("DELETE FROM routes", []).unwrap();
    drop(c);
    let e = open(config(dir.path(), &clock));
    assert!(e.get_route(r.id).is_err());
    assert_eq!(e.active_route_id(), Some(r.id));
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Route deleted; following the saved copy")
    );
    e.push_fix(fix_at(at(15.55), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 1);
}

// Going to another point of the followed route ("Skip" and its Undo).

fn saved_next(dir: &TempDir) -> u64 {
    let json = safety_value(dir, "follow").unwrap();
    serde_json::from_str::<serde_json::Value>(&json).unwrap()["next"]
        .as_u64()
        .unwrap()
}

fn invalid(r: Result<(), EngineError>) -> String {
    match r {
        Err(EngineError::InvalidInput(m)) => m,
        other => panic!("expected InvalidInput, got {other:?}"),
    }
}

fn follow_events(rx: &std::sync::mpsc::Receiver<EngineEvent>) -> Vec<EngineEvent> {
    drain(rx)
        .into_iter()
        .filter(|ev| matches!(ev, EngineEvent::Follow(_)))
        .collect()
}

#[test]
fn skip_is_saved_and_survives_a_restart() {
    let (dir, clock, e, r) = following_leg_one();
    assert_eq!(e.active_route_next(), Some(1));
    let rx = e.subscribe();
    e.go_to_route_point(r.id, 1, 2).unwrap();
    assert_eq!(saved_next(&dir), 2);
    assert_eq!(e.active_route_next(), Some(2));
    // The status is for the new point at once, from the last fix.
    let st = e.follow_status().unwrap();
    assert_eq!((st.next_index, st.next_name.as_str()), (2, "C"));
    assert!(!st.finished);
    assert!(st.var.is_some());
    let ev = follow_events(&rx);
    assert!(
        matches!(&ev[..], [EngineEvent::Follow(Some(s))] if s.next_index == 2),
        "{ev:?}"
    );
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), Some(r.id));
    // Known with no fix.
    assert_eq!(e.follow_status(), None);
    assert_eq!(e.active_route_next(), Some(2));
    // And back again (Undo).
    e.go_to_route_point(r.id, 2, 1).unwrap();
    assert_eq!(saved_next(&dir), 1);
}

#[test]
fn skip_with_a_stale_from_is_refused() {
    let (dir, _clock, e, r) = following_leg_one();
    let rx = e.subscribe();
    assert_eq!(
        invalid(e.go_to_route_point(r.id, 0, 1)),
        "The next point has changed"
    );
    // Pressed twice: the second is refused, and no point is skipped twice.
    e.go_to_route_point(r.id, 1, 2).unwrap();
    assert_eq!(
        invalid(e.go_to_route_point(r.id, 1, 2)),
        "The next point has changed"
    );
    assert_eq!(invalid(e.go_to_route_point(r.id, 2, 3)), "No such point");
    assert_eq!(e.active_route_next(), Some(2));
    assert_eq!(saved_next(&dir), 2);
    assert_eq!(follow_events(&rx).len(), 1, "a refusal sends nothing");
}

#[test]
fn skip_of_another_route_is_refused() {
    let (dir, _clock, e, r) = following_leg_one();
    assert_eq!(
        invalid(e.go_to_route_point(uuid::Uuid::new_v4(), 1, 2)),
        "This route is not being followed"
    );
    assert_eq!(e.active_route_next(), Some(1));
    assert_eq!(saved_next(&dir), 1);
    e.deactivate_route();
    assert_eq!(e.active_route_next(), None);
    assert_eq!(
        invalid(e.go_to_route_point(r.id, 1, 2)),
        "This route is not being followed"
    );
    assert_eq!(safety_value(&dir, "follow"), None);
}

#[test]
fn skip_during_mob_is_refused() {
    let (dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    assert_eq!(e.active_route_next(), None);
    assert_eq!(
        invalid(e.go_to_route_point(r.id, 1, 2)),
        "Clear the MOB first"
    );
    // The suspended route is untouched, in the file and in memory.
    assert_eq!(safety_value(&dir, "follow"), None);
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route_next(), Some(1));
    e.push_fix(fix_at(at(15.55), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 1);
}

#[test]
fn skip_with_no_fix_keeps_following_without_a_status() {
    // No fix since the restart.
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let e = open(config(dir.path(), &clock));
    let rx = e.subscribe();
    e.go_to_route_point(r.id, 1, 2).unwrap();
    assert_eq!(e.follow_status(), None);
    assert_eq!(e.active_route_next(), Some(2));
    assert_eq!(saved_next(&dir), 2);
    assert!(matches!(
        &follow_events(&rx)[..],
        [EngineEvent::Follow(None)]
    ));
    // The next fix gives a status.
    e.push_fix(fix_at(at(15.65), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 2);

    // A fix too old, or too poor, does not count: the old status goes.
    clock.advance(15);
    e.go_to_route_point(r.id, 2, 1).unwrap();
    assert_eq!(e.follow_status(), None);
    assert_eq!(e.active_route_id(), Some(r.id));
    e.push_fix(fix_at(at(15.55), &clock));
    let mut poor = fix_at(at(15.55), &clock);
    poor.accuracy_m = Some(500.0);
    e.push_fix(poor);
    e.go_to_route_point(r.id, 1, 2).unwrap();
    assert_eq!(e.follow_status(), None);
    assert_eq!(saved_next(&dir), 2);
}

/// Follow a route that ends where it starts, with the next point the far
/// one and the boat back at the end.
fn following_out_and_back() -> (TempDir, FakeClock, Engine, dhruva_engine::Route) {
    let (dir, clock, e) = setup();
    let mut r = trip("Out and back");
    r.points[1].pos = at(15.9);
    r.points[2].pos = at(15.5);
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    e.push_fix(fix_at(at(15.45), &clock));
    e.push_fix(fix_at(at(15.5), &clock));
    assert_eq!(e.active_route_next(), Some(1));
    (dir, clock, e, r)
}

#[test]
fn skip_to_a_last_point_already_reached_finishes_like_an_arrival() {
    let (dir, clock, e, r) = following_out_and_back();
    let rx = e.subscribe();
    e.go_to_route_point(r.id, 1, 2).unwrap();
    let ev = drain(&rx);
    let follow: Vec<_> = ev
        .iter()
        .filter(|ev| matches!(ev, EngineEvent::Follow(_)))
        .collect();
    assert!(
        matches!(&follow[..], [EngineEvent::Follow(Some(s))] if s.finished),
        "{follow:?}"
    );
    assert!(
        ev.iter().any(|ev| matches!(ev, EngineEvent::GpsRequest(_))),
        "the GPS need changes as on an arrival: {ev:?}"
    );
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.active_route_next(), None);
    assert_eq!(e.follow_status(), None);
    assert_eq!(safety_value(&dir, "follow"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
}

/// A skip to a point the boat has already reached lands on the one after,
/// `active_route_next` says so, and going back from there sticks: the same
/// fix does not move it on again.
#[test]
fn skip_past_a_reached_point_says_where_it_landed_and_going_back_sticks() {
    let (_dir, clock, e) = setup();
    let mut r = trip("There, back and on");
    r.points[1].pos = at(15.9);
    r.points[2].pos = at(15.5);
    let mut last = r.points[2].clone();
    last.id = uuid::Uuid::new_v4();
    last.name = "D".into();
    last.pos = at(15.2);
    r.points.push(last);
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    e.push_fix(fix_at(at(15.45), &clock));
    e.push_fix(fix_at(at(15.5), &clock));
    assert_eq!(e.active_route_next(), Some(1));
    e.go_to_route_point(r.id, 1, 2).unwrap();
    assert_eq!(e.active_route_next(), Some(3));
    assert_eq!(
        invalid(e.go_to_route_point(r.id, 2, 1)),
        "The next point has changed"
    );
    e.go_to_route_point(r.id, 3, 1).unwrap();
    assert_eq!(e.active_route_next(), Some(1));
    assert_eq!(e.follow_status().unwrap().next_index, 1);
}

#[test]
fn deactivate_forgets_the_follow_and_its_note() {
    let (dir, clock, e, _r) = following_leg_one();
    e.deactivate_route();
    assert_eq!(safety_value(&dir, "follow"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
}

#[test]
fn activating_again_clears_the_restored_note() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert!(e.follow_note().is_some());
    e.activate_route(r.id).unwrap();
    assert_eq!(e.follow_note(), None);
}

#[test]
fn unreadable_follow_is_kept_and_nothing_is_followed() {
    let (dir, clock, e, _r) = following_leg_one();
    drop(e);
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute(
            "UPDATE state SET value = '{not json' WHERE key = 'follow'",
            [],
        )
        .unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Saved route following could not be restored")
    );
    assert_eq!(safety_value(&dir, "follow").as_deref(), Some("{not json"));
    // Fixes are fine.
    e.push_fix(fix_at(pos(), &clock));
}

#[test]
fn follow_with_bad_values_is_not_restored() {
    let (dir, clock, e, _r) = following_leg_one();
    drop(e);
    let json = safety_value(&dir, "follow").unwrap();
    let bad = json.replace("\"next\":1", "\"next\":7");
    assert_ne!(json, bad);
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute("UPDATE state SET value = ?1 WHERE key = 'follow'", [&bad])
        .unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Saved route following could not be restored")
    );
    assert_eq!(safety_value(&dir, "follow"), Some(bad));
}

#[test]
fn failed_follow_save_never_stops_following_and_is_retried_on_the_next_change() {
    let (dir, clock, e) = setup();
    let r = trip("Harbour run");
    e.save_route(&r).unwrap();
    e.fail_safety_writes(true);
    e.activate_route(r.id).unwrap();
    assert_eq!(e.active_route_id(), Some(r.id));
    e.push_fix(fix_at(pos(), &clock));
    e.push_fix(fix_at(at(15.5), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 1);
    assert_eq!(safety_value(&dir, "follow"), None, "nothing could be saved");
    // The file works again; the next change (arrival at B) saves it.
    e.fail_safety_writes(false);
    e.push_fix(fix_at(at(15.6), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 2);
    let saved = safety_value(&dir, "follow").expect("saved after the retry");
    assert!(saved.contains("\"next\":2"), "{saved}");
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), Some(r.id));
}

#[test]
fn editing_route_does_not_change_followed_legs() {
    let (dir, clock, e, r) = following_leg_one();
    let mut edited = r.clone();
    edited.points[1].pos = at(16.5);
    edited.points[1].name = "Z".into();
    e.save_route(&edited).unwrap();
    e.push_fix(fix_at(at(15.55), &clock));
    let st = e.follow_status().unwrap();
    assert_eq!((st.next_index, st.next_name.as_str()), (1, "B"));
    assert!(st.dtw_nm < 4.0, "still aims at the old B: {}", st.dtw_nm);
    // And so after a restart.
    drop(e);
    let e = open(config(dir.path(), &clock));
    e.push_fix(fix_at(at(15.55), &clock));
    let st = e.follow_status().unwrap();
    assert_eq!(st.next_name, "B");
    assert!(st.dtw_nm < 4.0);
    let _ = dir;
}

// Fix round 1: order of the MOB save and the follow move; retries.

/// Log every write to `state` (key order) in table `wlog`, in the safety file.
fn log_safety_writes(dir: &TempDir) {
    Connection::open(safety_path(dir))
        .unwrap()
        .execute_batch(
            "CREATE TABLE wlog (n INTEGER PRIMARY KEY AUTOINCREMENT, key TEXT);
             CREATE TRIGGER wlog_ins AFTER INSERT ON state
               BEGIN INSERT INTO wlog (key) VALUES (NEW.key); END;
             CREATE TRIGGER wlog_upd AFTER UPDATE ON state
               BEGIN INSERT INTO wlog (key) VALUES (NEW.key); END;",
        )
        .unwrap();
}

fn logged_keys(dir: &TempDir) -> Vec<String> {
    let c = Connection::open(safety_path(dir)).unwrap();
    let mut st = c.prepare("SELECT key FROM wlog ORDER BY n").unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Refuse writes of `key` in the safety file.
fn refuse_key(dir: &TempDir, key: &str) {
    Connection::open(safety_path(dir))
        .unwrap()
        .execute_batch(&format!(
            "CREATE TRIGGER refuse_{key} BEFORE INSERT ON state WHEN NEW.key = '{key}'
               BEGIN SELECT RAISE(ABORT, 'refused'); END;"
        ))
        .unwrap();
}

#[test]
fn mob_press_saves_the_mob_before_the_follow_move() {
    let (dir, _clock, e, _r) = following_leg_one();
    log_safety_writes(&dir);
    e.mark_mob();
    let keys = logged_keys(&dir);
    let mob = keys.iter().position(|k| k == "mob").expect("mob saved");
    let sus = keys
        .iter()
        .position(|k| k == "follow_suspended")
        .expect("route suspended");
    assert!(mob < sus, "{keys:?}");
}

#[test]
fn mob_is_saved_and_route_offered_when_the_follow_move_fails() {
    let (dir, clock, e, _r) = following_leg_one();
    refuse_key(&dir, "follow_suspended");
    e.mark_mob();
    drop(e);
    assert!(safety_value(&dir, "mob").is_some());
    let e = open(config(dir.path(), &clock));
    assert_eq!(
        active(e.mob_state()).suspended_route.as_deref(),
        Some("Harbour run")
    );
    assert_eq!(e.active_route_id(), None);
}

#[test]
fn failed_deactivate_delete_is_retried_and_route_does_not_return() {
    let (dir, clock, e, _r) = following_leg_one();
    e.fail_safety_writes(true);
    e.deactivate_route();
    assert!(safety_value(&dir, "follow").is_some(), "the delete failed");
    e.fail_safety_writes(false);
    clock.advance(10);
    e.tick();
    assert_eq!(safety_value(&dir, "follow"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
}

#[test]
fn failed_activate_save_is_retried_and_the_new_route_comes_back() {
    let (dir, clock, e, _a) = following_leg_one();
    let b = trip("Second run");
    e.save_route(&b).unwrap();
    e.fail_safety_writes(true);
    e.activate_route(b.id).unwrap();
    e.fail_safety_writes(false);
    // Before the retry the file still holds the first route.
    assert!(
        safety_value(&dir, "follow")
            .unwrap()
            .contains("Harbour run")
    );
    clock.advance(10);
    e.tick();
    assert!(safety_value(&dir, "follow").unwrap().contains("Second run"));
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), Some(b.id));
}

#[test]
fn retry_waits_for_ten_seconds() {
    let (dir, clock, e, _r) = following_leg_one();
    e.fail_safety_writes(true);
    e.deactivate_route();
    e.fail_safety_writes(false);
    clock.advance(3);
    e.tick();
    assert!(safety_value(&dir, "follow").is_some(), "too early");
}

#[test]
fn discard_also_removes_a_follow_the_press_could_not_move() {
    let (dir, clock, e, _r) = following_leg_one();
    refuse_key(&dir, "follow_suspended");
    e.mark_mob();
    e.clear_mob(0).unwrap();
    e.discard_suspended_route();
    assert_eq!(safety_value(&dir, "follow"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
}

#[test]
fn deactivate_removes_an_unreadable_follow_too() {
    let (dir, clock, e, _r) = following_leg_one();
    drop(e);
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute(
            "UPDATE state SET value = '{not json' WHERE key = 'follow'",
            [],
        )
        .unwrap();
    let e = open(config(dir.path(), &clock));
    assert!(e.follow_note().is_some());
    e.deactivate_route();
    assert_eq!(safety_value(&dir, "follow"), None);
    assert_eq!(e.follow_note(), None);
}

#[test]
fn restored_note_goes_when_the_followed_route_is_deleted() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert!(e.follow_note().is_some());
    e.delete_route(r.id).unwrap();
    assert_eq!(e.follow_note(), None);
    assert_eq!(safety_value(&dir, "follow"), None);
}

#[test]
fn mob_press_clears_the_restored_note() {
    let (dir, clock, e, _r) = following_leg_one();
    drop(e);
    let e = open(config(dir.path(), &clock));
    e.push_fix(fix_at(pos(), &clock));
    assert!(e.follow_note().is_some());
    e.mark_mob();
    assert_eq!(e.follow_note(), None);
}

#[test]
fn clearing_the_suspended_route_removes_follow_suspended_when_activating_anew() {
    // `follow_suspended` of a route that is no longer suspended goes with
    // the next reconcile.
    let (dir, clock, e, _r) = following_leg_one();
    e.mark_mob();
    e.clear_mob(0).unwrap();
    e.fail_safety_writes(true);
    e.discard_suspended_route();
    e.fail_safety_writes(false);
    assert!(safety_value(&dir, "follow_suspended").is_some());
    clock.advance(10);
    e.tick();
    assert_eq!(safety_value(&dir, "follow_suspended"), None);
}

// Task 8: the engine opens and runs its alarms when main is broken.

const CORRUPT_PREFIX: &str = "Marks, routes and tracks could not be opened: ";
const CORRUPT_SUFFIX: &str = ". The file has not been changed.";

fn file_hash(path: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::fs::read(path).unwrap().hash(&mut h);
    h.finish()
}

/// Replace main (and its side files) with pseudo-random bytes; returns the
/// file's hash.
fn corrupt_main(dir: &TempDir) -> u64 {
    let main = main_path(dir);
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", main.display()));
    }
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let bytes: Vec<u8> = (0..20_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    std::fs::write(&main, bytes).unwrap();
    file_hash(&main)
}

/// Open on a data folder whose main is broken; waits for the first try at
/// main to end.
fn open_broken(dir: &TempDir, clock: &FakeClock) -> Engine {
    let e = Engine::open(config(dir.path(), clock)).expect("open succeeds without main");
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    e
}

fn bad_files(dir: &TempDir) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir.path().join("data"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("dhruva.sqlite.bad-")
        })
        .collect();
    v.sort();
    v
}

#[test]
fn main_corrupt_engine_opens_and_watches_restore() {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    let st = active(e.mark_mob());
    let id = st.marks[0].id;
    drop(e);
    let hash = corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    assert_eq!(e.boat_gps(), Some(true));
    assert_eq!(active(e.mob_state()).marks[0].id, id);
    let err = e.data_store_error().expect("main is unavailable");
    assert!(err.can_start_new);
    assert!(err.message.starts_with(CORRUPT_PREFIX), "{}", err.message);
    assert!(err.message.ends_with(CORRUPT_SUFFIX), "{}", err.message);
    // The chart scan says why it could not settle its group.
    assert!(
        e.chart_errors().iter().any(|(_, m)| m == &err.message),
        "{:?}",
        e.chart_errors()
    );
    // Lists give the reason, not an empty answer.
    assert!(matches!(
        e.list_waypoints(),
        Err(dhruva_engine::EngineError::DataUnavailable(m)) if m == err.message
    ));
    drop(e);
    assert_eq!(file_hash(&main_path(&dir)), hash, "the file is untouched");
}

#[test]
fn writes_refused_while_main_corrupt() {
    use dhruva_engine::EngineError::DataUnavailable;
    let (dir, clock, e) = setup();
    drop(e);
    let hash = corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    let wp = route_of("x").points[0].clone();
    assert!(matches!(e.save_waypoint(&wp), Err(DataUnavailable(_))));
    assert!(matches!(
        e.save_route(&route_of("r")),
        Err(DataUnavailable(_))
    ));
    assert!(matches!(e.start_track("t"), Err(DataUnavailable(_))));
    assert!(matches!(
        e.gpx_import(
            &dir.path().join("none.gpx"),
            &dhruva_engine::GpxSelection::default()
        ),
        Err(DataUnavailable(_))
    ));
    assert!(matches!(e.set_chart_detail(1), Err(DataUnavailable(_))));
    drop(e);
    assert_eq!(file_hash(&main_path(&dir)), hash);
}

#[test]
fn follow_works_with_main_corrupt() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let hash = corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    assert_eq!(e.active_route_id(), Some(r.id));
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Following Harbour run (restored)")
    );
    e.push_fix(fix_at(at(15.55), &clock));
    let st = e.follow_status().unwrap();
    assert_eq!((st.next_index, st.next_name.as_str()), (1, "B"));
    // Deleting the route is refused and following goes on.
    assert!(matches!(
        e.delete_route(r.id),
        Err(dhruva_engine::EngineError::DataUnavailable(_))
    ));
    assert_eq!(e.active_route_id(), Some(r.id));
    assert!(safety_value(&dir, "follow").is_some());
    e.push_fix(fix_at(at(15.65), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 2);
    drop(e);
    assert_eq!(file_hash(&main_path(&dir)), hash);
}

#[test]
fn start_new_data_file_keeps_bad_and_pairs() {
    let (dir, clock, e) = setup();
    // On a healthy main the button does nothing.
    assert!(matches!(
        e.start_new_data_file(),
        Err(dhruva_engine::EngineError::InvalidInput(_))
    ));
    arm(&e, &clock);
    drop(e);
    let hash = corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    let rx = e.subscribe();
    // A MOB while main is down: its track waits in the queue.
    let track = {
        e.push_fix(fix_at(pos(), &clock));
        e.mark_mob();
        e.recording_track().expect("the press starts a track")
    };
    for i in 0..5 {
        clock.advance(1);
        let p = LatLon {
            lat: pos().lat + f64::from(i) * STEP_15M_DEG,
            lon: pos().lon,
        };
        e.push_fix(fix_at(p, &clock));
    }
    e.start_new_data_file().unwrap();
    assert_eq!(e.data_store_error(), None);
    let events = common::drain(&rx);
    assert!(events.contains(&dhruva_engine::EngineEvent::DataStore(None)));
    assert!(events.contains(&dhruva_engine::EngineEvent::DataChanged));
    // The old file is kept as it was, under its new name.
    let bad = bad_files(&dir);
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert_eq!(file_hash(&bad[0]), hash);
    // The new one is paired with the safety file.
    let id = Connection::open(safety_path(&dir))
        .unwrap()
        .query_row("SELECT value FROM meta WHERE key = 'store_id'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
    assert_eq!(main_setting(&dir, "safety_store_id"), Some(id));
    assert_eq!(e.list_waypoints().unwrap().len(), 0);
    // What was queued, and what is recorded now, lands in the new file.
    clock.advance(1);
    e.push_fix(fix_at(
        LatLon {
            lat: pos().lat + 9.0 * STEP_15M_DEG,
            lon: pos().lon,
        },
        &clock,
    ));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    assert!(point_count(&dir, track) >= 5, "the queued points arrived");
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    drop(e);
    assert_eq!(file_hash(&bad[0]), hash, "nothing was written to .bad");
}

#[test]
fn main_missing_after_pairing_makes_new_with_notice() {
    let (dir, clock, e) = setup();
    // A fresh install says nothing.
    assert_eq!(e.take_data_notice(), None);
    e.save_waypoint(&route_of("x").points[0]).unwrap();
    arm(&e, &clock);
    drop(e);
    let main = main_path(&dir);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", main.display()));
    }
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.data_store_error(), None);
    assert_eq!(
        e.take_data_notice().as_deref(),
        Some("Marks, routes and tracks file was missing; a new one was started.")
    );
    assert_eq!(e.take_data_notice(), None, "given once");
    assert!(main.exists());
    assert_eq!(e.list_waypoints().unwrap().len(), 0);
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    let id = Connection::open(safety_path(&dir))
        .unwrap()
        .query_row("SELECT value FROM meta WHERE key = 'store_id'", [], |r| {
            r.get::<_, String>(0)
        })
        .unwrap();
    assert_eq!(main_setting(&dir, "safety_store_id"), Some(id));
}

/// Save a 5 m safety depth, deeper than the default.
fn save_5m(e: &Engine) -> S52Settings {
    let s = S52Settings {
        safety_m: 5.0,
        ..S52Settings::default()
    };
    e.save_s52_depths(s.clone()).unwrap();
    s
}

/// The defaults are in use and the app is told the saved depths are lost.
fn assert_depths_lost(e: &Engine) {
    assert_eq!(e.s52_settings(), S52Settings::default());
    assert!(e.s52_restore_error().is_some(), "no depth warning");
}

/// Save the depths, which ends the warning, also after a restart.
fn confirm_depths(dir: &TempDir, clock: &FakeClock, e: Engine) {
    e.save_s52_depths(S52Settings::default()).unwrap();
    assert_eq!(e.s52_restore_error(), None);
    drop(e);
    let e = open(config(dir.path(), clock));
    assert_eq!(e.s52_restore_error(), None);
}

#[test]
fn first_install_has_no_depth_warning() {
    let (dir, clock, e) = setup();
    assert_eq!(e.s52_restore_error(), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.s52_restore_error(), None);
}

#[test]
fn damaged_main_warns_about_depths_until_they_are_saved() {
    let (dir, clock, e) = setup();
    save_5m(&e);
    drop(e);
    corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    assert_depths_lost(&e);
    e.start_new_data_file().unwrap();
    assert_depths_lost(&e);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_depths_lost(&e);
    confirm_depths(&dir, &clock, e);
}

#[test]
fn missing_main_warns_about_depths_until_they_are_saved() {
    let (dir, clock, e) = setup();
    save_5m(&e);
    drop(e);
    let main = main_path(&dir);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", main.display()));
    }
    let e = open(config(dir.path(), &clock));
    assert_depths_lost(&e);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_depths_lost(&e);
    confirm_depths(&dir, &clock, e);
}

#[test]
fn locked_main_warns_about_depths_until_it_opens() {
    let (dir, clock, e) = setup();
    let mine = save_5m(&e);
    drop(e);
    let main_lock = lock(&main_path(&dir));
    let e = open_broken(&dir, &clock);
    assert_depths_lost(&e);
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert_eq!(e.s52_settings(), mine);
    assert_eq!(e.s52_restore_error(), None);
}

#[test]
fn settings_save_with_main_damaged_is_refused() {
    let (dir, clock, e) = setup();
    drop(e);
    corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    let other = S52Settings {
        category: DisplayCategory::Other,
        ..S52Settings::default()
    };
    assert!(matches!(
        e.set_s52_settings(other),
        Err(dhruva_engine::EngineError::DataUnavailable(_))
    ));
    assert_depths_lost(&e);
}

#[test]
fn main_locked_at_open_watches_first() {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    e.save_waypoint(&route_of("x").points[0]).unwrap();
    drop(e);
    let main_lock = lock(&main_path(&dir));
    let releaser = std::thread::spawn(move || {
        // The test's own clock: main is locked for 6 s in all.
        std::thread::sleep(std::time::Duration::from_secs(6));
        main_lock.execute_batch("ROLLBACK").unwrap();
    });
    // Not a timing check: a hang guard. `open` waits 600 ms for main at
    // most; one that waited out main's 5 s lock is what this catches.
    let _one = common::timing::one_timing_test_at_a_time();
    let t = Instant::now();
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(
        t.elapsed() < HANG_GUARD,
        "open took {:?}, it must not wait out main's lock",
        t.elapsed()
    );
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    let err = e.data_store_error().expect("main is not open yet");
    assert!(!err.can_start_new, "a locked file is never replaced");
    // Ticks run: with no fix the watch is lost after 30 s.
    clock.advance(31);
    e.tick();
    assert!(matches!(e.anchor_state(), AnchorState::GpsLost { .. }));
    // Lists and writes say why, at once.
    assert!(matches!(
        e.list_waypoints(),
        Err(dhruva_engine::EngineError::DataUnavailable(_))
    ));
    // After the release the retry opens it, within 10 s.
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert_eq!(e.data_store_error(), None);
    assert_eq!(e.list_waypoints().unwrap().len(), 1);
    releaser.join().unwrap();
}

/// The cause the app is given while main is down.
fn down_cause(e: &Engine) -> Option<DataStoreCause> {
    e.data_store_error().map(|err| err.cause)
}

#[test]
fn damaged_main_says_damaged() {
    let (dir, clock, e) = setup();
    drop(e);
    corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    assert_eq!(down_cause(&e), Some(DataStoreCause::Damaged));
    assert!(e.data_store_error().unwrap().can_start_new);
}

#[test]
fn newer_main_says_another_cause() {
    let (dir, clock, e) = setup();
    drop(e);
    Connection::open(main_path(&dir))
        .unwrap()
        .pragma_update(None, "user_version", 999)
        .unwrap();
    let e = open_broken(&dir, &clock);
    let err = e.data_store_error().expect("main is unavailable");
    assert_eq!(err.cause, DataStoreCause::Other);
    assert!(!err.can_start_new);
}

#[test]
fn locked_main_says_opening_then_in_use_and_comes_back_by_itself() {
    let (dir, clock, e) = setup();
    drop(e);
    let main_lock = lock(&main_path(&dir));
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    // The first try still waits on the lock (5 s; `open` waits 600 ms).
    assert_eq!(down_cause(&e), Some(DataStoreCause::Opening));
    assert!(!e.data_store_error().unwrap().can_start_new);
    e.set_data_retry(std::time::Duration::from_millis(100));
    let rx = e.subscribe();
    common::timing::wait_until("the first try to end", || {
        down_cause(&e) != Some(DataStoreCause::Opening)
    });
    let err = e.data_store_error().expect("main is locked");
    assert_eq!(err.cause, DataStoreCause::InUse);
    assert!(!err.can_start_new);
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert_eq!(e.data_store_error(), None);
    // The app was told both.
    let events = common::drain(&rx);
    assert!(events.contains(&dhruva_engine::EngineEvent::DataStore(Some(err))));
    assert!(events.contains(&dhruva_engine::EngineEvent::DataStore(None)));
}

#[test]
fn route_check_runs_when_main_opens_late() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let c = Connection::open(main_path(&dir)).unwrap();
    c.execute("DELETE FROM route_points", []).unwrap();
    c.execute("DELETE FROM routes", []).unwrap();
    drop(c);
    let main_lock = lock(&main_path(&dir));
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(5_500));
        main_lock.execute_batch("ROLLBACK").unwrap();
    });
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    e.set_data_retry(std::time::Duration::from_millis(100));
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Following Harbour run (restored)")
    );
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert_eq!(e.active_route_id(), Some(r.id));
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Route deleted; following the saved copy")
    );
    releaser.join().unwrap();
}

#[test]
fn v4_keys_are_restored_when_main_opens_late() {
    // A v4 folder (no safety file) whose main is busy at open: the watch and
    // the MOB come back when main opens and the split has copied them.
    let anchor = anchor_json();
    let mob = mob_json_after(1);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), Some(&anchor), Some(&mob));
    let main_lock = lock(&main_path(&dir));
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(5_500));
        main_lock.execute_batch("ROLLBACK").unwrap();
    });
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    e.set_data_retry(std::time::Duration::from_millis(100));
    assert!(matches!(e.anchor_state(), AnchorState::Disarmed));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    assert_eq!(active(e.mob_state()).marks.len(), 1);
    releaser.join().unwrap();
    drop(e);
    assert_eq!(main_setting(&dir, "anchor"), None);
}

// Task 9: the safety file is missing, corrupt or locked at open. The engine
// opens, sounds StateLost and shows the restore strips; it never starts
// silent.

const ANCHOR_LOST: &str = "Anchor watch state was lost. Arm again if needed.";
const MOB_LOST: &str = "MOB STATE LOST ON RESTART \u{2014} mark again if still needed";
const NEW_FILE_SECS: u64 = 25;

fn safety_meta(dir: &TempDir, key: &str) -> Option<String> {
    Connection::open(safety_path(dir))
        .unwrap()
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .unwrap()
}

fn state_lost(a: &MobActive) -> bool {
    a.causes
        .iter()
        .any(|c| c.cause == dhruva_engine::MobCause::StateLost)
}

fn remove_safety(dir: &TempDir) {
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", safety_path(dir).display()));
    }
}

fn corrupt_safety(dir: &TempDir) {
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", safety_path(dir).display()));
    }
    let mut x: u64 = 0x1234_5678_9abc_def1;
    let bytes: Vec<u8> = (0..9_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    std::fs::write(safety_path(dir), bytes).unwrap();
}

fn safety_bad_files(dir: &TempDir) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir.path().join("data"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("dhruva-safety.sqlite.bad-")
        })
        .collect();
    v.sort();
    v
}

/// The engine sounds StateLost with the two strips set.
fn assert_sounds_lost(e: &Engine, why: &str) {
    let a = active(e.mob_state());
    assert!(state_lost(&a), "StateLost is raised");
    assert!(a.sounding, "and sounding");
    assert!(a.marks.is_empty(), "no marks are invented");
    let text = e.mob_restore_error().expect("the MOB strip is set");
    assert_eq!(text, why);
    assert_eq!(e.anchor_restore_error().as_deref(), Some(ANCHOR_LOST));
    assert!(matches!(e.anchor_state(), AnchorState::Disarmed));
    assert_eq!(e.boat_gps(), None);
}

/// A folder with an armed watch, Boat GPS and a MOB, plus old v4 keys
/// planted in main as a restored backup would leave them.
fn paired_folder_with_state() -> (TempDir, FakeClock) {
    let anchor = anchor_json();
    let mob = mob_json_after(1);
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    e.mark_mob();
    drop(e);
    let c = Connection::open(main_path(&dir)).unwrap();
    for (k, v) in [("anchor", anchor.as_str()), ("mob", mob.as_str())] {
        c.execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", [k, v])
            .unwrap();
    }
    c.execute(
        "INSERT INTO settings (key, value) VALUES ('boat_gps', 'true')",
        [],
    )
    .unwrap();
    (dir, clock)
}

#[test]
fn safety_corrupt_sounds_state_lost_and_keeps_bad() {
    let (dir, clock) = paired_folder_with_state();
    corrupt_safety(&dir);
    let e = Engine::open(config(dir.path(), &clock)).expect("open succeeds");
    let bad = safety_bad_files(&dir);
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert_sounds_lost(
        &e,
        &format!(
            "{MOB_LOST} (the safety file could not be read; a copy is in {})",
            bad[0].display()
        ),
    );
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    // Main's leftover keys are never used, and are cleaned out.
    assert_sounds_lost(
        &e,
        &format!(
            "{MOB_LOST} (the safety file could not be read; a copy is in {})",
            bad[0].display()
        ),
    );
    assert_eq!(main_setting(&dir, "anchor"), None);
    assert_eq!(main_setting(&dir, "mob"), None);
    assert_eq!(safety_value(&dir, "anchor"), None);
    assert_eq!(safety_value(&dir, "mob"), None);
    assert_eq!(safety_bad_files(&dir).len(), 1, "one .bad, once");
    // The new file is usable: arming works.
    e.set_boat_gps(true).unwrap();
    assert_eq!(safety_value(&dir, "boat_gps").as_deref(), Some("true"));
}

#[test]
fn safety_corrupt_twice_never_overwrites_an_older_bad_file() {
    let (dir, clock) = paired_folder_with_state();
    corrupt_safety(&dir);
    drop(Engine::open(config(dir.path(), &clock)).unwrap());
    let first = safety_bad_files(&dir);
    assert_eq!(first.len(), 1);
    let kept = std::fs::read(&first[0]).unwrap();
    corrupt_safety(&dir);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(matches!(e.mob_state(), MobState::Active(_)));
    drop(e);
    let both = safety_bad_files(&dir);
    assert_eq!(both.len(), 2, "{both:?}");
    assert_eq!(std::fs::read(&first[0]).unwrap(), kept);
}

#[test]
fn safety_missing_while_paired_sounds_state_lost() {
    let (dir, clock) = paired_folder_with_state();
    remove_safety(&dir);
    let e = Engine::open(config(dir.path(), &clock)).expect("open succeeds");
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert_sounds_lost(
        &e,
        &format!("{MOB_LOST} (the safety file could not be read)"),
    );
    // Old keys in main are never taken up.
    assert_eq!(safety_value(&dir, "anchor"), None);
    assert_eq!(safety_value(&dir, "mob"), None);
    assert_eq!(main_setting(&dir, "anchor"), None);
    assert!(safety_bad_files(&dir).is_empty(), "nothing to keep");
    // The loss is recorded, so another open sounds at once.
    assert!(safety_meta(&dir, "lost").is_some());
}

#[test]
fn fresh_install_does_not_sound() {
    let (dir, clock, e) = setup();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.mob_restore_error(), None);
    assert_eq!(e.anchor_restore_error(), None);
    assert!(matches!(e.anchor_state(), AnchorState::Disarmed));
    drop(e);
    assert_eq!(safety_meta(&dir, "lost"), None);
    // Nor does the second start.
    let e = open(config(dir.path(), &clock));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.mob_restore_error(), None);
    assert_eq!(e.anchor_restore_error(), None);
}

#[test]
fn v4_upgrade_does_not_sound() {
    let anchor = anchor_json();
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), Some(&anchor), None);
    let e = open(config(dir.path(), &clock));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.anchor_restore_error(), None);
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
}

#[test]
fn main_and_safety_both_missing_is_a_fresh_install() {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    drop(e);
    remove_safety(&dir);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", main_path(&dir).display()));
    }
    let e = open(config(dir.path(), &clock));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.anchor_restore_error(), None);
}

/// Hold the safety file's write lock across `open` and for `secs` in all.
/// Returns the join handle of the thread that lets go.
fn hold_safety_lock(dir: &TempDir, secs: u64) -> std::thread::JoinHandle<()> {
    let held = lock(&safety_path(dir));
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(secs));
        held.execute_batch("ROLLBACK").unwrap();
    })
}

#[test]
fn safety_locked_at_open_then_restored() {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    let id = active(e.mark_mob()).marks[0].id;
    drop(e);
    let releaser = hold_safety_lock(&dir, 7);
    let e = Engine::open(config(dir.path(), &clock)).expect("open succeeds");
    assert_sounds_lost(
        &e,
        &format!("{MOB_LOST} (the safety file could not be read)"),
    );
    // Every write is refused while the file is locked.
    assert!(e.set_boat_gps(true).is_err());
    assert!(e.arm_anchor(Some(pos()), 50.0).is_err());
    assert!(
        safety_bad_files(&dir).is_empty(),
        "a locked file is not renamed"
    );
    // After the release, the retry takes up what the file holds.
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert!(!matches!(e.anchor_state(), AnchorState::Disarmed));
    assert_eq!(e.anchor_restore_error(), None);
    assert_eq!(e.boat_gps(), Some(true));
    let a = active(e.mob_state());
    assert!(!state_lost(&a));
    assert_eq!(a.marks.len(), 1);
    assert_eq!(a.marks[0].id, id);
    assert_eq!(e.mob_restore_error(), None);
    // And the file takes writes again.
    e.set_boat_gps(false).unwrap();
    assert_eq!(safety_value(&dir, "boat_gps").as_deref(), Some("false"));
}

#[test]
fn safety_locked_with_nothing_stored_clears_the_strips() {
    let (dir, clock, e) = setup();
    drop(e);
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(state_lost(&active(e.mob_state())));
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.mob_restore_error(), None);
    assert_eq!(e.anchor_restore_error(), None);
}

#[test]
fn safety_locked_mob_pressed_meanwhile_keeps_both() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    let stored_id = active(e.mark_mob()).marks[0].id;
    let stored = safety_value(&dir, "mob").expect("saved");
    drop(e);
    // 1. The file is locked at start.
    let releaser = hold_safety_lock(&dir, 7);
    clock.advance(30);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(state_lost(&active(e.mob_state())));
    // 2. A new MOB is pressed: it sounds, and is NOT SAVED.
    e.push_fix(fix_at(pos(), &clock));
    clock.advance(5);
    let new_id = active(e.mark_mob()).marks.last().unwrap().id;
    assert_ne!(new_id, stored_id);
    assert!(active(e.mob_state()).save_error.is_some());
    // 3. The file unlocks; 4. after the retry both marks are there, the
    // alarm sounds, and both are saved.
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    let a = active(e.mob_state());
    let ids: Vec<_> = a.marks.iter().map(|m| m.id).collect();
    assert_eq!(ids, vec![stored_id, new_id], "stored first, oldest first");
    assert!(a.marks[0].pressed_at < a.marks[1].pressed_at);
    assert!(a.sounding, "the alarm keeps sounding");
    assert_eq!(a.save_error, None);
    let live: serde_json::Value =
        serde_json::from_str(&safety_value(&dir, "mob").expect("saved")).unwrap();
    let saved: Vec<String> = live["marks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(saved, vec![stored_id.to_string(), new_id.to_string()]);
    // The stored JSON is also kept, as it was.
    assert_eq!(
        safety_value(&dir, "mob_unreadable").as_deref(),
        Some(stored.as_str())
    );
    assert_eq!(e.anchor_restore_error(), None);
}

#[test]
fn safety_locked_unreadable_stored_mob_is_copied_aside_and_named() {
    let (dir, clock, e) = setup();
    drop(e);
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute("INSERT INTO state (key, value) VALUES ('mob', '{junk')", [])
        .unwrap();
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    let new_id = active(e.mark_mob()).marks.last().unwrap().id;
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert_eq!(
        safety_value(&dir, "mob_unreadable").as_deref(),
        Some("{junk")
    );
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 1);
    assert_eq!(a.marks[0].id, new_id);
    assert!(e.mob_restore_error().unwrap().contains("MOB STATE LOST"));
}

#[test]
fn locked_at_open_while_following_resumes_following() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert_eq!(e.active_route_id(), None);
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert_eq!(e.active_route_id(), Some(r.id));
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Following Harbour run (restored)")
    );
    e.push_fix(fix_at(at(15.55), &clock));
    assert_eq!(e.follow_status().unwrap().next_index, 1, "same leg");
}

#[test]
fn a_route_dropped_while_locked_does_not_come_back_from_the_stored_one() {
    let (dir, clock, e, _r) = following_leg_one();
    drop(e);
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    // The user says "stop following" while the file is locked.
    e.deactivate_route();
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert_eq!(e.active_route_id(), None);
}

#[test]
fn placeholder_mob_track_is_stopped_and_the_users_recording_resumes() {
    let (dir, clock, e) = setup();
    let mine = e.start_track("mine").unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    drop(e);
    watch_recording_deletes(&dir);
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(state_lost(&active(e.mob_state())));
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.recording_track(), Some(mine));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    assert_eq!(recording_deletes(&dir), 0, "a kill would leave nothing");
}

#[test]
fn safety_missing_and_main_damaged_sounds_and_the_new_file_does_not_alarm_twice() {
    let (dir, clock) = paired_folder_with_state();
    remove_safety(&dir);
    corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    assert_sounds_lost(
        &e,
        &format!("{MOB_LOST} (the safety file could not be read)"),
    );
    e.start_new_data_file().unwrap();
    assert!(state_lost(&active(e.mob_state())), "still sounding");
    e.clear_mob(0).unwrap();
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.mob_restore_error(), None);
    assert_eq!(e.anchor_restore_error(), None);
}

#[test]
fn safety_locked_never_overwrites_an_older_unreadable_copy() {
    let (dir, clock, e) = setup();
    e.push_fix(fix_at(pos(), &clock));
    e.mark_mob();
    let stored = safety_value(&dir, "mob").expect("saved");
    drop(e);
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute(
            "INSERT INTO state (key, value) VALUES ('mob_unreadable', 'older junk')",
            [],
        )
        .unwrap();
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    e.mark_mob();
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert_eq!(
        safety_value(&dir, "mob_unreadable").as_deref(),
        Some("older junk")
    );
    assert_eq!(
        safety_value(&dir, "mob_unreadable_2").as_deref(),
        Some(stored.as_str())
    );
}

#[test]
fn two_engines_after_a_loss_both_sound() {
    let (dir, clock) = paired_folder_with_state();
    remove_safety(&dir);
    let a = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(a.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(state_lost(&active(a.mob_state())));
    // The second engine finds main busy, so its own split cannot say
    // anything: the marker in the safety file does.
    let held = lock(&main_path(&dir));
    let b = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(
        state_lost(&active(b.mob_state())),
        "the second engine sounds"
    );
    assert!(active(b.mob_state()).sounding);
    assert_eq!(b.anchor_restore_error().as_deref(), Some(ANCHOR_LOST));
    held.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn lost_marker_stays_until_the_state_lost_mob_is_cleared() {
    let (dir, clock) = paired_folder_with_state();
    remove_safety(&dir);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    // Silenced, then restarted: it sounds again.
    e.silence_mob();
    drop(e);
    let e = open(config(dir.path(), &clock));
    let a = active(e.mob_state());
    assert!(state_lost(&a) && a.sounding);
    assert!(safety_meta(&dir, "lost").is_some());
    // Cleared: gone for good.
    e.clear_mob(0).unwrap();
    assert_eq!(safety_meta(&dir, "lost"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.mob_restore_error(), None);
    assert_eq!(e.anchor_restore_error(), None);
}

#[test]
fn restore_late_does_not_rearm_a_watch_disarmed_this_run() {
    let anchor = anchor_json();
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), Some(&anchor), None);
    let main_lock = lock(&main_path(&dir));
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(5_500));
        main_lock.execute_batch("ROLLBACK").unwrap();
    });
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    e.set_data_retry(std::time::Duration::from_millis(100));
    e.set_boat_gps(true).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    e.arm_anchor(None, 80.0).unwrap();
    e.disarm_anchor().unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(matches!(e.anchor_state(), AnchorState::Disarmed));
    releaser.join().unwrap();
    drop(e);
    // The copied old watch must not come back at the next start either.
    assert_eq!(safety_value(&dir, "anchor"), None);
    let e = open(config(dir.path(), &clock));
    assert!(matches!(e.anchor_state(), AnchorState::Disarmed));
}

#[test]
fn new_data_file_checks_the_followed_route_and_clears_the_stale_chart_error() {
    let (dir, clock, e, _r) = following_leg_one();
    drop(e);
    corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    let old = e.data_store_error().unwrap().message;
    assert!(e.chart_errors().iter().any(|(_, m)| m == &old));
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Following Harbour run (restored)")
    );
    e.start_new_data_file().unwrap();
    assert_eq!(
        e.follow_note().as_deref(),
        Some("Route deleted; following the saved copy")
    );
    assert!(
        !e.chart_errors().iter().any(|(_, m)| m == &old),
        "{:?}",
        e.chart_errors()
    );
}

#[test]
fn zero_byte_main_counts_as_missing() {
    let (dir, clock, e) = setup();
    drop(e);
    for ext in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", main_path(&dir).display()));
    }
    std::fs::write(main_path(&dir), b"").unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.data_store_error(), None);
    assert_eq!(
        e.take_data_notice().as_deref(),
        Some("Marks, routes and tracks file was missing; a new one was started.")
    );
}

#[test]
fn new_data_file_copes_with_the_old_file_gone() {
    let (dir, clock, e) = setup();
    drop(e);
    corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    // The user (or another program) removes it before the button is tapped.
    std::fs::remove_file(main_path(&dir)).unwrap();
    e.start_new_data_file().unwrap();
    assert_eq!(e.data_store_error(), None);
    assert!(bad_files(&dir).is_empty());
}

#[test]
fn damaged_safety_file_moved_aside_then_locked_never_goes_quiet() {
    let (dir, clock) = paired_folder_with_state();
    corrupt_safety(&dir);
    // Main is busy, so the split on the data-open thread cannot record the
    // loss first: the merge is the only one that can.
    let main_lock = lock(&main_path(&dir));
    let hooks = OpenHooks {
        bad_then_locked: true,
        ..OpenHooks::default()
    };
    let e = Engine::open_with_hooks(config(dir.path(), &clock), hooks).expect("open succeeds");
    let bad = safety_bad_files(&dir);
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert_sounds_lost(
        &e,
        &format!(
            "{MOB_LOST} (the safety file could not be read; a copy is in {})",
            bad[0].display()
        ),
    );
    // The new file opens on the retry. It holds no record of the loss yet:
    // the engine records it, and the alarm and the strips stay.
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert_sounds_lost(
        &e,
        &format!(
            "{MOB_LOST} (the safety file could not be read; a copy is in {})",
            bad[0].display()
        ),
    );
    assert!(safety_meta(&dir, "lost").is_some());
    main_lock.execute_batch("ROLLBACK").unwrap();
    drop(e);
    // And a later start sounds again.
    let e = open(config(dir.path(), &clock));
    assert!(state_lost(&active(e.mob_state())));
}

#[test]
fn new_data_file_while_the_safety_file_is_locked_pairs_at_the_next_open() {
    let (dir, clock, e) = setup();
    arm(&e, &clock);
    drop(e);
    corrupt_main(&dir);
    let releaser = hold_safety_lock(&dir, 7);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    let err = e.data_store_error().expect("main is damaged");
    assert!(err.can_start_new);
    // The id cannot be read now: the button still works, once.
    e.start_new_data_file().expect("the new file is made");
    assert_eq!(e.data_store_error(), None);
    assert_eq!(bad_files(&dir).len(), 1);
    assert!(e.start_new_data_file().is_err(), "the file is healthy now");
    assert_eq!(bad_files(&dir).len(), 1, "a second tap moves nothing");
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    drop(e);
    // The next open pairs the new file with the safety file.
    let e = open(config(dir.path(), &clock));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    drop(e);
    let id = safety_meta(&dir, "store_id").unwrap();
    assert_eq!(main_setting(&dir, "safety_store_id"), Some(id));
}

#[test]
fn two_engines_opening_together_after_a_loss_both_sound() {
    for round in 0..5 {
        let (dir, clock) = paired_folder_with_state();
        remove_safety(&dir);
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let (b, cfg) = (barrier.clone(), config(dir.path(), &clock));
                std::thread::spawn(move || {
                    b.wait();
                    Engine::open(cfg).unwrap()
                })
            })
            .collect();
        let engines: Vec<Engine> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for (i, e) in engines.iter().enumerate() {
            assert!(
                e.wait_for_data_open(std::time::Duration::from_secs(20)),
                "round {round} engine {i}"
            );
            let a = active(e.mob_state());
            assert!(state_lost(&a) && a.sounding, "round {round} engine {i}");
            assert_eq!(
                e.anchor_restore_error().as_deref(),
                Some(ANCHOR_LOST),
                "round {round} engine {i}"
            );
        }
    }
}

#[test]
fn v4_upgrade_with_a_damaged_main_sounds_state_lost() {
    // Pinned ruling: we cannot tell whether the unreadable main held an
    // armed watch or a MOB, so the engine fails safe.
    let anchor = anchor_json();
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), Some(&anchor), None);
    corrupt_main(&dir);
    let e = open_broken(&dir, &clock);
    assert_sounds_lost(
        &e,
        &format!("{MOB_LOST} (the safety file could not be read)"),
    );
}

#[test]
fn new_data_file_sounds_when_the_data_thread_could_not_tell() {
    let (dir, clock) = paired_folder_with_state();
    remove_safety(&dir);
    corrupt_main(&dir);
    let hooks = OpenHooks {
        data_thread_blind_to_safety: true,
        ..OpenHooks::default()
    };
    let e = Engine::open_with_hooks(config(dir.path(), &clock), hooks).unwrap();
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    e.start_new_data_file().unwrap();
    assert_sounds_lost(
        &e,
        &format!("{MOB_LOST} (the safety file could not be read)"),
    );
}

#[test]
fn a_followed_route_deleted_while_locked_does_not_come_back() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    e.delete_route(r.id).unwrap();
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
    // The stored copy is gone too, so a restart does not bring it back.
    assert_eq!(safety_value(&dir, "follow"), None);
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
}

#[test]
fn an_unrelated_route_deleted_while_locked_still_lets_the_stored_follow_resume() {
    let (dir, clock, e, r) = following_leg_one();
    let other = trip("Other run");
    e.save_route(&other).unwrap();
    drop(e);
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    e.delete_route(other.id).unwrap();
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert_eq!(e.active_route_id(), Some(r.id));
    assert!(safety_value(&dir, "follow").is_some());
}

#[test]
fn a_press_on_a_locked_file_with_a_followed_route_tries_the_file_once() {
    let (dir, clock, e, _r) = following_leg_one();
    let held = lock(&safety_path(&dir));
    e.push_fix(fix_at(pos(), &clock));
    let after_fix = e.safety_write_attempts();
    e.mark_mob();
    assert_eq!(
        e.safety_write_attempts() - after_fix,
        1,
        "the save waits once; the follow move waits for the retry"
    );
    held.execute_batch("ROLLBACK").unwrap();
    // The retry moves the route to "suspended".
    clock.advance(10);
    e.tick();
    assert!(safety_value(&dir, "mob").is_some());
    assert!(safety_value(&dir, "follow_suspended").is_some());
    assert_eq!(safety_value(&dir, "follow"), None);
}

#[test]
fn placeholder_track_stop_keeps_the_users_recording_when_main_opens_late() {
    let (dir, clock, e) = setup();
    let mine = e.start_track("mine").unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    drop(e);
    // Both files are held by the test and let go by it, in order: the safety
    // file first (the merge runs), main after the merge is seen.
    let safety_lock = lock(&safety_path(&dir));
    let main_lock = lock(&main_path(&dir));
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    e.set_data_retry(std::time::Duration::from_millis(100));
    e.set_safety_retry(std::time::Duration::from_millis(100));
    safety_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert!(e.data_store_error().is_some(), "main is still held");
    assert!(matches!(e.mob_state(), MobState::Inactive));
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(30)));
    assert_eq!(e.recording_track(), Some(mine));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    drop(e);
    assert_eq!(
        main_setting(&dir, "recording_track"),
        Some(mine.to_string())
    );
}

/// An engine whose split is held back until `go` is sent.
fn open_held(dir: &TempDir, clock: &FakeClock) -> (Engine, std::sync::mpsc::Sender<()>) {
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let hooks = OpenHooks {
        before_split: Some(std::sync::Arc::new(move || {
            // A closed channel (the test ended) also lets it go.
            let _ = wait.lock().unwrap().recv();
        })),
        ..OpenHooks::default()
    };
    let e = Engine::open_with_hooks(config(dir.path(), clock), hooks).unwrap();
    (e, go)
}

#[test]
fn engine_that_loses_the_migration_race_still_restores_watch_and_mob() {
    // X opens the v4 folder (its safety file is new, so it restores
    // nothing), then Y's split migrates before X's split runs. X must still
    // take up the watch and the MOB that the file now holds.
    let anchor = anchor_json();
    let mob = mob_json_after(2);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), Some(&anchor), Some(&mob));
    let (x, go) = open_held(&dir, &clock);
    let y = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(y.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(!matches!(y.anchor_state(), AnchorState::Disarmed));
    go.send(()).unwrap();
    assert!(x.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert!(
        !matches!(x.anchor_state(), AnchorState::Disarmed),
        "X is armed"
    );
    assert_eq!(active(x.mob_state()).marks.len(), 2, "X has the MOB");
}

#[test]
fn several_engines_opening_a_v4_folder_together_all_restore() {
    let anchor = anchor_json();
    let mob = mob_json_after(1);
    for round in 0..5 {
        let dir = TempDir::new().unwrap();
        let clock = FakeClock::new();
        v4_folder(dir.path(), Some(&anchor), Some(&mob));
        let n = 4;
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(n));
        let handles: Vec<_> = (0..n)
            .map(|_| {
                let (b, cfg) = (barrier.clone(), config(dir.path(), &clock));
                std::thread::spawn(move || {
                    b.wait();
                    Engine::open(cfg).unwrap()
                })
            })
            .collect();
        let engines: Vec<Engine> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for (i, e) in engines.iter().enumerate() {
            assert!(
                e.wait_for_data_open(std::time::Duration::from_secs(20)),
                "round {round} engine {i}"
            );
            assert!(
                !matches!(e.anchor_state(), AnchorState::Disarmed),
                "round {round} engine {i}: armed"
            );
            assert_eq!(
                active(e.mob_state()).marks.len(),
                1,
                "round {round} engine {i}: MOB"
            );
        }
    }
}

#[test]
fn mob_pressed_before_the_split_is_merged_with_the_v4_mob() {
    let older = mob_json_after(1);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    v4_folder(dir.path(), None, Some(&older));
    let (e, go) = open_held(&dir, &clock);
    e.push_fix(fix_at(pos(), &clock));
    clock.advance(60);
    e.mark_mob();
    assert_eq!(active(e.mob_state()).marks.len(), 1);
    go.send(()).unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    let a = active(e.mob_state());
    assert_eq!(a.marks.len(), 2, "the stored mark joins the live one");
    assert!(
        a.marks[0].pressed_at < a.marks[1].pressed_at,
        "oldest first"
    );
    assert!(a.sounding, "still sounding");
    drop(e);
    // The v4 JSON is kept in an unreadable key, and `mob` holds both marks.
    assert_eq!(
        safety_value(&dir, "mob_unreadable").as_deref(),
        Some(older.as_str())
    );
    let saved = safety_value(&dir, "mob").unwrap();
    assert_eq!(saved.matches("\"pressed_at\"").count(), 2, "{saved}");
}

#[test]
fn clear_on_the_waiting_placeholder_keeps_an_unread_backup_file() {
    let newer = mob_json_after(2);
    let dir = TempDir::new().unwrap();
    let clock = FakeClock::new();
    drop(open(config(dir.path(), &clock)));
    // The safety file is locked at open: the engine could not read the
    // backup file, so it must not delete it.
    std::fs::write(sidecar(&dir), &newer).unwrap();
    let held = lock(&safety_path(&dir));
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(e.clear_mob(0).is_err(), "the write is refused while locked");
    assert!(sidecar(&dir).exists(), "the unread backup file is kept");
    held.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn a_late_main_that_changes_the_follow_note_sends_an_event_after_the_change() {
    let (dir, clock, e, r) = following_leg_one();
    drop(e);
    let c = Connection::open(main_path(&dir)).unwrap();
    c.execute("DELETE FROM route_points", []).unwrap();
    c.execute("DELETE FROM routes", []).unwrap();
    drop(c);
    let main_lock = lock(&main_path(&dir));
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    let rx = e.subscribe();
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    assert_eq!(e.active_route_id(), Some(r.id));
    // The app re-reads the note on `DataChanged`; the one that follows the
    // note's change must come after it, not before (`DataStore` comes first).
    let events: Vec<_> = rx.try_iter().collect();
    let store = events
        .iter()
        .position(|ev| matches!(ev, dhruva_engine::EngineEvent::DataStore(None)));
    let changed = events
        .iter()
        .rposition(|ev| matches!(ev, dhruva_engine::EngineEvent::DataChanged));
    assert!(
        matches!((store, changed), (Some(s), Some(c)) if c > s),
        "{events:?}"
    );
}

fn has_anchor_event(events: &[dhruva_engine::EngineEvent]) -> bool {
    events
        .iter()
        .any(|ev| matches!(ev, dhruva_engine::EngineEvent::Anchor(_)))
}

fn has_mob_event(events: &[dhruva_engine::EngineEvent]) -> bool {
    events
        .iter()
        .any(|ev| matches!(ev, dhruva_engine::EngineEvent::Mob(_)))
}

#[test]
fn a_late_loss_sends_anchor_and_mob_events_with_the_new_errors() {
    let (dir, clock) = paired_folder_with_state();
    remove_safety(&dir);
    let main_lock = lock(&main_path(&dir));
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    let rx = e.subscribe();
    main_lock.execute_batch("ROLLBACK").unwrap();
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(20)));
    // The app re-reads both errors on these events.
    let events: Vec<_> = rx.try_iter().collect();
    assert_eq!(e.anchor_restore_error().as_deref(), Some(ANCHOR_LOST));
    assert!(e.mob_restore_error().is_some());
    assert!(has_anchor_event(&events), "{events:?}");
    assert!(has_mob_event(&events), "{events:?}");
}

#[test]
fn a_late_merge_that_clears_the_anchor_error_sends_an_anchor_event() {
    let (dir, clock, e) = setup();
    drop(e);
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert_eq!(e.anchor_restore_error().as_deref(), Some(ANCHOR_LOST));
    let rx = e.subscribe();
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    // The watch stays disarmed, so only the error changed.
    assert!(matches!(e.anchor_state(), AnchorState::Disarmed));
    assert_eq!(e.anchor_restore_error(), None);
    let events: Vec<_> = rx.try_iter().collect();
    assert!(has_anchor_event(&events), "{events:?}");
    assert_eq!(e.mob_restore_error(), None);
    assert!(has_mob_event(&events), "{events:?}");
}

/// Three chart folders, each with a KAP over the test position.
fn order_charts(dir: &TempDir) -> Vec<PathBuf> {
    let b = dhruva_core::Bounds {
        south: 15.0,
        west: 73.0,
        north: 16.0,
        east: 74.0,
    };
    let refs = [
        (0.0, 0.0, b.north, b.west),
        (4.0, 0.0, b.north, b.east),
        (4.0, 4.0, b.south, b.east),
        (0.0, 4.0, b.south, b.west),
    ];
    ["a", "b", "c"]
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let f = dir.path().join("charts").join(name);
            std::fs::create_dir_all(&f).unwrap();
            bsb_writer::write_bsb(
                &f.join("x.kap"),
                4,
                4,
                1,
                &[[0, 0, 0], [200, 20, 20]],
                &[1u8; 16],
                &refs,
                10_000 * (n as u32 + 1),
            );
            f
        })
        .collect()
}

/// One run: follow a route, watch the anchor, then drag. With `reorder`,
/// the folders are reordered and all charts but one hidden along the way.
/// Returns what the route following and the anchor said at each step.
fn order_run(reorder: bool) -> (Vec<String>, AnchorState) {
    let (dir, clock, e) = setup();
    let folders = order_charts(&dir);
    assert!(e.set_chart_dirs(folders.clone()).is_empty());
    let mut seen = Vec::new();
    let mut note = |e: &Engine, tag: &str| {
        seen.push(format!(
            "{tag}: {:?} {:?}",
            e.follow_status(),
            e.anchor_state()
        ));
    };
    let r = trip("Harbour run");
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    arm(&e, &clock);
    note(&e, "armed");
    if reorder {
        let rev: Vec<PathBuf> = folders.iter().rev().cloned().collect();
        e.set_chart_folder_order(&rev).unwrap();
        for f in &folders[1..] {
            e.set_chart_hidden(&f.join("x.kap"), true).unwrap();
        }
    }
    clock.advance(5);
    e.push_fix(fix_at(at(15.5), &clock));
    e.tick();
    note(&e, "leg");
    if reorder {
        e.set_chart_folder_order(&folders).unwrap();
    }
    // Drag: far outside the 50 m watch circle, for a few seconds.
    for _ in 0..10 {
        clock.advance(1);
        e.push_fix(fix_at(at(15.51), &clock));
        e.tick();
    }
    note(&e, "drag");
    (seen, e.anchor_state())
}

#[test]
fn folder_order_does_not_change_route_or_anchor() {
    let (plain, plain_state) = order_run(false);
    let (moved, moved_state) = order_run(true);
    assert_eq!(plain, moved);
    // The failure path: a dragging anchor raises its alarm either way.
    assert!(plain_state.is_alarm(), "{plain_state:?}");
    assert!(moved_state.is_alarm(), "{moved_state:?}");
}

/// Follow `trip` to its end: the last fix arrives at C.
fn finish_trip(e: &Engine, clock: &FakeClock) {
    for lat in [15.6, 15.7] {
        clock.advance(1);
        e.push_fix(fix_at(at(lat), clock));
    }
}

#[test]
fn finished_route_is_no_longer_followed_and_stays_so_after_restart() {
    // Issue #142: the follower stayed after the last point, was saved as
    // `finished` and came back as followed after a restart.
    let (dir, clock, e, r) = following_leg_one();
    let events = e.subscribe();
    finish_trip(&e, &clock);
    let finished: Vec<_> = events
        .try_iter()
        .filter_map(|ev| match ev {
            dhruva_engine::EngineEvent::Follow(Some(st)) if st.finished => Some(st),
            _ => None,
        })
        .collect();
    assert_eq!(finished.len(), 1, "the arrival is sent once");
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_status(), None);
    assert_eq!(safety_value(&dir, "follow"), None);
    // Later fixes and a MOB press find no route.
    clock.advance(1);
    e.push_fix(fix_at(at(15.8), &clock));
    assert_eq!(e.follow_status(), None);
    assert_eq!(active(e.mark_mob()).suspended_route, None);
    e.clear_mob(0).unwrap();
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route_id(), None);
    assert_eq!(e.follow_note(), None);
    // The route itself is kept.
    assert_eq!(e.get_route(r.id).unwrap(), r);
}

#[test]
fn finished_follow_left_in_the_file_is_dropped_at_open() {
    let (dir, clock, e, _r) = following_leg_one();
    e.fail_safety_writes(true);
    finish_trip(&e, &clock);
    assert_eq!(e.active_route_id(), None, "dropped in memory at once");
    let left = safety_value(&dir, "follow").expect("the delete failed");
    assert!(!left.contains("\"finished\":true"), "{left}");
    // Killed before the tick's retry. The file still holds the last
    // unfinished state (restored and finished again at the next fix);
    // an older version left a finished one, which open must drop.
    drop(e);
    let finished = left.replace("\"finished\":false", "\"finished\":true");
    assert_ne!(left, finished);
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute(
            "UPDATE state SET value = ?1 WHERE key = 'follow'",
            [&finished],
        )
        .unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(
        e.active_route_id(),
        None,
        "a finished route is not restored"
    );
    assert_eq!(e.follow_note(), None);
    assert_eq!(safety_value(&dir, "follow"), None, "and it is forgotten");
}

#[test]
fn finished_suspended_route_is_not_offered_after_restart() {
    // A file from an older version: the MOB suspended a finished route.
    let (dir, clock, e, _r) = following_leg_one();
    e.mark_mob();
    drop(e);
    let saved = safety_value(&dir, "follow_suspended").unwrap();
    let finished = saved.replace("\"finished\":false", "\"finished\":true");
    assert_ne!(saved, finished);
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute(
            "UPDATE state SET value = ?1 WHERE key = 'follow_suspended'",
            [&finished],
        )
        .unwrap();
    let e = open(config(dir.path(), &clock));
    assert_eq!(active(e.mob_state()).suspended_route, None);
    assert_eq!(e.clear_mob(0).unwrap().resume_route, None);
    assert_eq!(safety_value(&dir, "follow_suspended"), None);
}

#[test]
fn route_edited_during_mob_resumes_with_its_new_points() {
    // Issue #141: the resume used the copy taken at the press.
    let (dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    let mut edited = r.clone();
    edited.points[1].pos = at(16.5);
    edited.points[1].name = "Z".into();
    e.save_route(&edited).unwrap();
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route_id(), Some(r.id));
    let saved = safety_value(&dir, "follow").unwrap();
    assert!(saved.contains("\"Z\""), "{saved}");
    assert_eq!(safety_value(&dir, "follow_suspended"), None);
    // New points, followed from the first one as after any edit.
    expect_new_points(&e, &clock);
}

/// After a resume of the edited `trip`: A first, then Z at 16.5.
fn expect_new_points(e: &Engine, clock: &FakeClock) {
    clock.advance(1);
    e.push_fix(fix_at(at(15.45), clock));
    assert_eq!(e.follow_status().unwrap().next_name, "A");
    clock.advance(1);
    e.push_fix(fix_at(at(15.5), clock));
    let st = e.follow_status().unwrap();
    assert_eq!((st.next_index, st.next_name.as_str()), (1, "Z"));
    assert!((st.dtw_nm - 60.0).abs() < 1.0, "{}", st.dtw_nm);
}

#[test]
fn route_edited_during_mob_resumes_with_its_new_points_after_restart() {
    let (dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    drop(e);
    let e = open(config(dir.path(), &clock));
    let mut edited = r.clone();
    edited.points.truncate(2);
    edited.points[1].pos = at(16.5);
    edited.points[1].name = "Z".into();
    e.save_route(&edited).unwrap();
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    expect_new_points(&e, &clock);
}

#[test]
fn unedited_route_resumes_where_it_was() {
    let (_dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    // Saved again, unchanged (e.g. edit mode opened and closed).
    e.save_route(&r).unwrap();
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    clock.advance(1);
    e.push_fix(fix_at(at(15.55), &clock));
    assert_eq!(e.follow_status().unwrap().next_name, "B");
}

#[test]
fn route_gone_from_main_resumes_from_the_saved_copy() {
    // Main lost the route behind the engine's back (another program, a
    // restored backup): the copy is all there is, so it is followed.
    let (dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    drop(e);
    let c = Connection::open(main_path(&dir)).unwrap();
    c.execute("DELETE FROM route_points", []).unwrap();
    c.execute("DELETE FROM routes", []).unwrap();
    drop(c);
    let e = open(config(dir.path(), &clock));
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route_id(), Some(r.id));
    clock.advance(1);
    e.push_fix(fix_at(at(15.55), &clock));
    assert_eq!(e.follow_status().unwrap().next_name, "B");
}

#[test]
fn route_edited_during_mob_while_the_safety_file_fails_resumes_new_after_a_kill() {
    // The edit reached main but not the safety file, then the app died:
    // the open takes main's points for the suspended route.
    let (dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    e.fail_safety_writes(true);
    let mut edited = r.clone();
    edited.points[1].pos = at(16.5);
    edited.points[1].name = "Z".into();
    e.save_route(&edited).unwrap();
    let left = safety_value(&dir, "follow_suspended").unwrap();
    assert!(left.contains("\"B\""), "the write failed: {left}");
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(10)));
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    expect_new_points(&e, &clock);
}

#[test]
fn active_route_is_the_copy_that_is_followed() {
    let (dir, clock, e, r) = following_leg_one();
    // Edited in main but not activated again: the old points are followed.
    let mut edited = r.clone();
    edited.points[1].name = "Z".into();
    e.save_route(&edited).unwrap();
    assert_eq!(e.active_route(), Some(r.clone()));
    // Gone from main after a restart: still the copy.
    drop(e);
    let c = Connection::open(main_path(&dir)).unwrap();
    c.execute("DELETE FROM route_points", []).unwrap();
    c.execute("DELETE FROM routes", []).unwrap();
    drop(c);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.active_route(), Some(r.clone()));
    // Suspended by a MOB: nothing is followed.
    e.mark_mob();
    assert_eq!(e.active_route(), None);
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route(), Some(r));
    e.deactivate_route();
    assert_eq!(e.active_route(), None);
}

#[test]
fn unedited_route_keeps_its_progress_across_a_restart_during_mob() {
    // The suspended copy comes back from JSON, where a position may move
    // by its last digit: that is not an edit (review of #141).
    let (dir, clock, e) = setup();
    let lats: Vec<f64> = (0..40)
        .map(|i| 15.5 + f64::from(i) * 0.0123456789)
        .collect();
    let moved = lats.iter().any(|&lat| {
        let back: f64 = serde_json::from_str(&serde_json::to_string(&lat).unwrap()).unwrap();
        back != lat
    });
    assert!(moved, "the test needs a value that JSON moves");
    let mut r = trip("Tapped run");
    r.points = lats
        .iter()
        .enumerate()
        .map(|(i, &lat)| dhruva_engine::Waypoint {
            id: uuid::Uuid::new_v4(),
            name: format!("P{i}"),
            pos: at(lat),
            sym: None,
            note: None,
            created: None,
            eta: None,
        })
        .collect();
    e.save_route(&r).unwrap();
    e.activate_route(r.id).unwrap();
    e.push_fix(fix_at(pos(), &clock));
    e.push_fix(fix_at(at(lats[0]), &clock));
    assert_eq!(e.follow_status().unwrap().next_name, "P1");
    e.mark_mob();
    drop(e);
    let e = open(config(dir.path(), &clock));
    assert!(e.wait_for_data_open(std::time::Duration::from_secs(10)));
    // Saved again, unchanged, after the restart.
    e.save_route(&e.get_route(r.id).unwrap()).unwrap();
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    clock.advance(1);
    e.push_fix(fix_at(at(lats[0] + 0.005), &clock));
    assert_eq!(e.follow_status().unwrap().next_name, "P1");
}

#[test]
fn renamed_route_during_mob_keeps_its_progress() {
    let (_dir, clock, e, r) = following_leg_one();
    e.mark_mob();
    let mut renamed = r.clone();
    renamed.name = "Evening run".into();
    renamed.points[2].name = "Home".into();
    e.save_route(&renamed).unwrap();
    assert_eq!(
        active(e.mob_state()).suspended_route.as_deref(),
        Some("Evening run")
    );
    e.clear_mob(0).unwrap();
    e.resume_suspended_route().unwrap();
    assert_eq!(e.active_route(), Some(renamed));
    clock.advance(1);
    e.push_fix(fix_at(at(15.55), &clock));
    assert_eq!(e.follow_status().unwrap().next_name, "B");
}

#[test]
fn a_stored_live_mob_track_goes_on_after_a_locked_safety_file_opens() {
    for persons in [false, true] {
        let (dir, clock, e) = setup();
        let mine = persons.then(|| e.start_track("mine").unwrap());
        e.mark_mob();
        let id = e.recording_track().expect("a track records");
        assert!(mine.is_none_or(|m| m == id));
        assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
        drop(e);
        watch_recording_deletes(&dir);
        let releaser = hold_safety_lock(&dir, 6);
        let e = Engine::open(config(dir.path(), &clock)).unwrap();
        assert!(state_lost(&active(e.mob_state())));
        releaser.join().unwrap();
        e.set_safety_retry(std::time::Duration::from_millis(100));
        assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
        assert_eq!(e.recording_track(), Some(id), "persons: {persons}");
        assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
        assert_eq!(main_setting(&dir, "recording_track"), Some(id.to_string()));
        assert_eq!(recording_deletes(&dir), 0, "persons: {persons}");
        let kept = safety_value(&dir, "mob_track").expect("kept");
        assert!(kept.contains(&id.to_string()), "{kept}");
    }
}

/// Log every removal of `recording_track` in main. Between a removal and the
/// next recording, a kill would leave nothing recording.
fn watch_recording_deletes(dir: &TempDir) {
    Connection::open(main_path(dir))
        .unwrap()
        .execute_batch(
            "CREATE TABLE recording_deletes (v TEXT);
             CREATE TRIGGER recording_deleted AFTER DELETE ON settings
             WHEN OLD.key = 'recording_track'
             BEGIN INSERT INTO recording_deletes VALUES (OLD.value); END;",
        )
        .unwrap();
}

fn recording_deletes(dir: &TempDir) -> i64 {
    Connection::open(main_path(dir))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM recording_deletes", [], |r| r.get(0))
        .unwrap()
}

/// What a Clear leaves when main did not hear of it: the safety file has
/// man overboard's track `m` ended and the person's `p` to record again,
/// while main still names `m`. Returns (p, m).
fn cleared_but_main_names_the_mob_track() -> (TempDir, FakeClock, uuid::Uuid, uuid::Uuid) {
    let (dir, clock, e) = setup();
    let p = e.start_track("mine").unwrap();
    e.stop_track().unwrap();
    e.mark_mob();
    let m = e.recording_track().expect("the press starts a track");
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    e.clear_mob(0).unwrap();
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    drop(e);
    let mut kept: serde_json::Value =
        serde_json::from_str(&safety_value(&dir, "mob_track").expect("kept")).unwrap();
    assert_eq!(kept["ended"], true, "{kept}");
    kept["resume"] = serde_json::Value::String(p.to_string());
    Connection::open(safety_path(&dir))
        .unwrap()
        .execute(
            "UPDATE state SET value = ?1 WHERE key = 'mob_track'",
            [kept.to_string()],
        )
        .unwrap();
    Connection::open(main_path(&dir))
        .unwrap()
        .execute(
            "INSERT INTO settings (key, value) VALUES ('recording_track', ?1)
             ON CONFLICT(key) DO UPDATE SET value = ?1",
            [m.to_string()],
        )
        .unwrap();
    (dir, clock, p, m)
}

#[test]
fn an_ended_mob_track_named_by_main_gives_way_without_a_gap() {
    let (dir, clock, p, _m) = cleared_but_main_names_the_mob_track();
    watch_recording_deletes(&dir);
    let e = open(config(dir.path(), &clock));
    assert_eq!(e.recording_track(), Some(p));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    assert_eq!(main_setting(&dir, "recording_track"), Some(p.to_string()));
    assert_eq!(recording_deletes(&dir), 0);
}

#[test]
fn a_locked_safety_file_with_an_ended_mob_track_records_what_it_displaced() {
    let (dir, clock, p, _m) = cleared_but_main_names_the_mob_track();
    let releaser = hold_safety_lock(&dir, 6);
    let e = Engine::open(config(dir.path(), &clock)).unwrap();
    assert!(state_lost(&active(e.mob_state())));
    assert!(e.data_store_error().is_none(), "main has named the track");
    releaser.join().unwrap();
    e.set_safety_retry(std::time::Duration::from_millis(100));
    assert!(e.wait_for_safety_open(std::time::Duration::from_secs(NEW_FILE_SECS)));
    assert!(matches!(e.mob_state(), MobState::Inactive));
    assert_eq!(e.recording_track(), Some(p));
    assert!(e.flush_tracks(std::time::Duration::from_secs(10)));
    assert_eq!(main_setting(&dir, "recording_track"), Some(p.to_string()));
}
