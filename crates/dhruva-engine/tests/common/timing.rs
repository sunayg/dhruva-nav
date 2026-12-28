// SPDX-License-Identifier: GPL-3.0-or-later
//! Timing helpers shared by the GPX tests (`gpx.rs`) and the hand-run speed
//! suite (`gpx_speed.rs`): a real-clock engine, a ticker, a lock probe, a
//! waiting writer and big GPX files.

use chrono::{Duration, TimeZone, Utc};
use dhruva_core::LatLon;
use dhruva_engine::{Engine, EngineConfig, EngineError, GpxSelection, MobState};
use dhruva_gpx::{GpxPoint, GpxTrackHead, GpxWriter};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tempfile::TempDir;
use uuid::Uuid;

pub fn write_big_track(path: &Path, points: usize) {
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut w = GpxWriter::new(f, "test").unwrap();
    w.begin_track(&GpxTrackHead {
        name: Some("Big".into()),
        guid: None,
    })
    .unwrap();
    let t0 = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    for i in 0..points {
        let pos = LatLon {
            lat: 10.0 + i as f64 * 1e-6,
            lon: 70.0 + (i % 1000) as f64 * 1e-5,
        };
        w.track_point(0, pos, Some(t0 + Duration::seconds(i as i64)))
            .unwrap();
    }
    w.end_track().unwrap();
    w.finish().unwrap().flush().unwrap();
}

pub fn real_clock_engine(dir: &TempDir) -> Arc<Engine> {
    let cfg = EngineConfig {
        no_tick_thread: true,
        no_tides: true,
        storage_limited: false,
        own_gps_portable: false,
        library_dirs: vec![],
        may_be_empty_dirs: vec![],
        ..EngineConfig::new(dir.path().join("data"), vec![])
    };
    let e = Engine::open(cfg).unwrap();
    assert!(e.wait_for_first_chart_scan(std::time::Duration::from_secs(10)));
    Arc::new(e)
}

pub fn live_fix(pos: LatLon) -> dhruva_engine::PositionFix {
    dhruva_engine::PositionFix {
        pos,
        sog_kn: Some(0.0),
        cog_deg: None,
        accuracy_m: Some(5.0),
        time: Utc::now(),
        source: dhruva_engine::FixSource::Device,
    }
}

/// Ticks every 100 ms on a real clock until stopped; keeps the slowest tick.
/// Every tick is also counted, with the ways to main it took (`data` locks
/// and `aux` gets): a tick never takes one, so main's waits cannot reach it.
pub struct Ticker {
    stop: Arc<AtomicBool>,
    worst: Arc<Mutex<std::time::Duration>>,
    ticks: Arc<std::sync::atomic::AtomicUsize>,
    main_ways: Arc<std::sync::atomic::AtomicU64>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Ticker {
    pub fn start(e: &Arc<Engine>) -> Ticker {
        let stop = Arc::new(AtomicBool::new(false));
        let worst = Arc::new(Mutex::new(std::time::Duration::ZERO));
        let ticks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let main_ways = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let handle = {
            let (e, stop, worst, ticks, main_ways) = (
                e.clone(),
                stop.clone(),
                worst.clone(),
                ticks.clone(),
                main_ways.clone(),
            );
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    // The 100 ms beat of the test clock, not a wait for a job.
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let ways = Engine::main_ways_on_this_thread();
                    let t = Instant::now();
                    e.tick();
                    let d = t.elapsed();
                    main_ways
                        .fetch_add(Engine::main_ways_on_this_thread() - ways, Ordering::Relaxed);
                    let mut w = worst.lock().unwrap();
                    *w = (*w).max(d);
                    ticks.fetch_add(1, Ordering::Relaxed);
                }
            })
        };
        Ticker {
            stop,
            worst,
            ticks,
            main_ways,
            handle: Some(handle),
        }
    }

    /// Ticks made so far.
    pub fn count(&self) -> usize {
        self.ticks.load(Ordering::Relaxed)
    }

    /// Wait (no clock decides) until `n` more ticks than `from` have run.
    /// A tick that never ends hangs here; the guard names it.
    pub fn wait_for_ticks(&self, from: usize, n: usize) {
        wait_until("a tick", || self.count() >= from + n);
    }

    /// Stop; the slowest tick and how many ran. Fails if a tick took a way
    /// to main.
    pub fn finish(mut self) -> (std::time::Duration, usize) {
        self.stop.store(true, Ordering::Relaxed);
        self.handle.take().unwrap().join().unwrap();
        let ways = self.main_ways.load(Ordering::Relaxed);
        assert_eq!(ways, 0, "ticks took {ways} ways to main");
        (
            *self.worst.lock().unwrap(),
            self.ticks.load(Ordering::Relaxed),
        )
    }
}

/// How a "does not delay the watches" test checks. CI counts (`Count`): a
/// watch call takes no way to main and a bulk job takes `core` only to
/// send an event, so no clock decides. The hand-run `--release` speed
/// suite also holds calls to time limits (`Strict`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Check {
    Count,
    Strict,
}

/// A hang guard for a wait on something the test started: far above what
/// any machine needs, so only a hang reaches it.
pub const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(120);

/// Spin until `done` says so; a hang fails with `what`.
pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + HANG_GUARD;
    while !done() {
        assert!(Instant::now() < deadline, "{what} did not come (hang)");
        std::thread::yield_now();
    }
}

/// Run a watch call (tick, fix, arm, MOB press): it must take no way to
/// main on this thread, so main's waits cannot reach it.
pub fn off_main<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let ways = Engine::main_ways_on_this_thread();
    let r = f();
    assert_eq!(
        Engine::main_ways_on_this_thread(),
        ways,
        "{what} took a way to main (a data lock or the aux connection)"
    );
    r
}

/// `off_main`, and with `Strict` also under 1 s.
pub fn watch_call<T>(check: Check, what: &str, f: impl FnOnce() -> T) -> T {
    match check {
        Check::Count => off_main(what, f),
        Check::Strict => off_main(what, || timed(what, f)),
    }
}

/// Runs `f` and returns how often it took `core` on this thread.
pub fn core_takes<T>(f: impl FnOnce() -> T) -> (T, u64) {
    let before = Engine::core_locks_on_this_thread();
    let r = f();
    (r, Engine::core_locks_on_this_thread() - before)
}

/// A pause for `Engine::pause_import_in_write`: the import stops inside its
/// write transaction until `release` is called.
pub struct ImportPause {
    paused: std::sync::mpsc::Receiver<()>,
    go: std::sync::mpsc::Sender<()>,
}

impl ImportPause {
    /// Set on `e`: the next import pauses once it has written `rows` rows.
    pub fn set(e: &Engine, rows: usize) -> ImportPause {
        let (paused_tx, paused) = std::sync::mpsc::channel();
        let (go, go_rx) = std::sync::mpsc::channel::<()>();
        let go_rx = Mutex::new(go_rx);
        e.pause_import_in_write(
            rows,
            Arc::new(move || {
                let _ = paused_tx.send(());
                let _ = go_rx.lock().unwrap().recv();
            }),
        );
        ImportPause { paused, go }
    }

    /// Wait until the import is paused, holding the write lock of `db`
    /// (checked: another writer is refused).
    pub fn wait(&self, db: &Path) {
        self.paused
            .recv_timeout(HANG_GUARD)
            .expect("the import did not reach its pause");
        let c = rusqlite::Connection::open(db).unwrap();
        c.busy_timeout(std::time::Duration::ZERO).unwrap();
        assert!(
            c.execute_batch("BEGIN IMMEDIATE").is_err(),
            "the paused import does not hold the write lock"
        );
    }

    pub fn release(self) {
        let _ = self.go.send(());
    }
}

pub fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    assert!(
        t.elapsed().as_secs_f64() < 1.0,
        "{what} took {:?}",
        t.elapsed()
    );
    r
}

/// Like `timed`, with the limit given.
pub fn timed_within<T>(what: &str, limit: std::time::Duration, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    assert!(t.elapsed() < limit, "{what} took {:?}", t.elapsed());
    r
}

/// Spin until the import has written `rows` rows, or ends.
pub fn wait_for_rows<T>(e: &Engine, rows: usize, imp: &std::thread::JoinHandle<T>) {
    let deadline = Instant::now() + std::time::Duration::from_secs(120);
    while e.import_rows_written() < rows && !imp.is_finished() {
        assert!(Instant::now() < deadline, "the import did not start");
        std::thread::yield_now();
    }
}

/// The 100k-row timing tests measure the machine as well as the code, so
/// they never run beside each other.
static TIMING: Mutex<()> = Mutex::new(());

pub fn one_timing_test_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    TIMING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Import a track of `points` points while the watches work. `Count` (CI):
/// the import pauses inside a write transaction (it holds main's write
/// lock), and the anchor arm, a MOB press, a fix and a tick then take no
/// way to main and find `core` free; the import takes `core` once, to send
/// `DataChanged`. `Strict` (speed suite): the same calls during a running
/// import, each under 1 s, and every tick under 1 s.
pub fn timing_scenario(points: usize, check: Check) {
    let _one = one_timing_test_at_a_time();
    let dir = TempDir::new().unwrap();
    let e = real_clock_engine(&dir);
    let db = db_in(&dir);
    let file = dir.path().join("big.gpx");
    write_big_track(&file, points);
    let here = LatLon {
        lat: 15.4,
        lon: 73.8,
    };
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here));
    let ticker = Ticker::start(&e);
    let pause = (check == Check::Count).then(|| ImportPause::set(&e, 6_000));

    let imp = {
        let e = e.clone();
        let f = file.clone();
        std::thread::spawn(move || {
            let sel = GpxSelection {
                tracks: vec![0],
                ..Default::default()
            };
            let (r, core) = core_takes(|| e.gpx_import(&f, &sel).unwrap());
            assert_eq!(r.tracks, 1);
            core
        })
    };
    match &pause {
        Some(p) => {
            p.wait(&db);
            assert!(!e.core_held(), "the import holds `core` in a write");
            let from = ticker.count();
            ticker.wait_for_ticks(from, 1);
        }
        None => wait_for_rows(&e, 6_000, &imp),
    }
    assert!(
        !imp.is_finished(),
        "the import ended before the watches were used"
    );
    // Both writes go through `core` while the import is writing.
    watch_call(check, "arm_anchor", || e.arm_anchor(None, 30.0).unwrap());
    let st = watch_call(check, "mark_mob", || e.mark_mob());
    assert!(matches!(st, MobState::Active(_)));
    assert!(
        !imp.is_finished(),
        "the import ended too soon to prove anything"
    );
    watch_call(check, "push_fix", || e.push_fix(live_fix(here)));
    watch_call(check, "tick", || e.tick());
    if let Some(p) = pause {
        p.release();
    }
    let import_core = imp.join().unwrap();
    assert!(
        import_core <= 1,
        "the import took `core` {import_core} times (only to send DataChanged)"
    );
    assert!(matches!(e.mob_state(), MobState::Active(ref a) if a.save_error.is_none()));
    assert!(e.anchor_config().is_some());

    // The big track: list, open and delete.
    let list = match check {
        Check::Count => e.list_tracks().unwrap(),
        Check::Strict => timed("list_tracks", || e.list_tracks().unwrap()),
    };
    // The MOB press recorded a short track of its own.
    let big: Vec<_> = list.iter().filter(|t| t.points == points).collect();
    assert_eq!(big.len(), 1, "{list:?}");
    let id = big[0].id;
    let t = e.get_track(id).unwrap();
    assert_eq!(t.points.len(), points);
    drop(t);
    e.delete_track(id).unwrap();
    assert!(matches!(e.get_track(id), Err(EngineError::NotFound)));
    let (worst, ticks) = ticker.finish();
    if check == Check::Strict {
        assert!(ticks >= 5, "only {ticks} ticks ran");
        assert!(worst.as_secs_f64() < 1.0, "a tick took {worst:?}");
    }
    // The delete is chunked, but it removes every point.
    assert_eq!(points_of(&db, id), 0);
}

pub fn points_of(db: &Path, track: Uuid) -> i64 {
    rusqlite::Connection::open(db)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM track_points2 WHERE track_id = ?1",
            [track.to_string()],
            |r| r.get(0),
        )
        .unwrap()
}

/// A file of `n` marks with fixed guids (so a second import finds them),
/// then, if `track_points > 0`, one track.
pub fn write_marks_file(path: &Path, n: usize, track_points: usize) {
    write_marks_at(path, n, track_points, 0.0, 0.0, None);
}

/// Like `write_marks_file`, with the marks `shift` degrees north of where
/// they were, and the track (if any) with the guid `track_guid`.
pub fn write_marks_at(
    path: &Path,
    n: usize,
    track_points: usize,
    shift: f64,
    lon_shift: f64,
    track_guid: Option<Uuid>,
) {
    let f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut w = GpxWriter::new(f, "test").unwrap();
    for i in 0..n {
        w.waypoint(&GpxPoint {
            pos: LatLon {
                lat: 10.0 + shift + (i / 1000) as f64 * 1e-3,
                lon: 70.0 + lon_shift + (i % 1000) as f64 * 1e-4,
            },
            name: Some(format!("M{i}")),
            time: None,
            sym: None,
            desc: None,
            cmt: None,
            guid: Some(Uuid::from_u128(i as u128 + 1).to_string()),
        })
        .unwrap();
    }
    if track_points > 0 {
        w.begin_track(&GpxTrackHead {
            name: Some("Big".into()),
            guid: track_guid.map(|g| g.to_string()),
        })
        .unwrap();
        for i in 0..track_points {
            let pos = LatLon {
                lat: 20.0 + i as f64 * 1e-6,
                lon: 70.0,
            };
            w.track_point(0, pos, None).unwrap();
        }
        w.end_track().unwrap();
    }
    w.finish().unwrap().flush().unwrap();
}

/// Tries to take the write lock with no wait, over and over, until `done`.
/// Returns how often it got it and the longest stretch it was refused.
pub fn lock_probe(
    db: PathBuf,
    done: Arc<AtomicBool>,
) -> std::thread::JoinHandle<(usize, std::time::Duration)> {
    std::thread::spawn(move || {
        let c = rusqlite::Connection::open(db).unwrap();
        c.busy_timeout(std::time::Duration::ZERO).unwrap();
        let (mut got, mut longest) = (0usize, std::time::Duration::ZERO);
        let mut busy_since: Option<Instant> = None;
        let mut last_try = Instant::now();
        while !done.load(Ordering::Relaxed) {
            // A gap between two tries (the probe was not scheduled) is not
            // time the lock was held.
            if last_try.elapsed() > std::time::Duration::from_millis(50) {
                busy_since = None;
            }
            last_try = Instant::now();
            if c.execute_batch("BEGIN IMMEDIATE").is_ok() {
                c.execute_batch("ROLLBACK").unwrap();
                got += 1;
                if let Some(t) = busy_since.take() {
                    longest = longest.max(t.elapsed());
                }
            } else {
                busy_since.get_or_insert_with(Instant::now);
            }
            std::thread::yield_now();
        }
        if let Some(t) = busy_since {
            longest = longest.max(t.elapsed());
        }
        (got, longest)
    })
}

/// A writer like the MOB save: every 100 ms it writes with a 250 ms busy
/// wait. One refusal is allowed (the save retries); two in a row are not.
/// Returns its writes and whether it was refused twice running.
pub fn write_waiter(db: PathBuf, done: Arc<AtomicBool>) -> std::thread::JoinHandle<(usize, bool)> {
    std::thread::spawn(move || {
        let c = rusqlite::Connection::open(db).unwrap();
        c.busy_timeout(std::time::Duration::from_millis(250))
            .unwrap();
        let (mut writes, mut in_row, mut twice) = (0usize, 0usize, false);
        while !done.load(Ordering::Relaxed) {
            let r = c.execute(
                "INSERT INTO settings (key, value) VALUES ('waiter', 'x')
                 ON CONFLICT(key) DO UPDATE SET value = 'y'",
                [],
            );
            if r.is_ok() {
                writes += 1;
                in_row = 0;
            } else {
                in_row += 1;
                twice |= in_row >= 2;
            }
            // The 100 ms beat of the test, not a wait for a job.
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        (writes, twice)
    })
}

/// Run `sel` on `file` while the watches work: ticks every 100 ms, an
/// anchor arm, a MOB press and a fix, each under a second, and the write
/// lock never refused for a stretch near the MOB save's 250 ms.
pub fn watched_import(
    e: &Arc<Engine>,
    db: &Path,
    file: &Path,
    sel: GpxSelection,
    wait_calls: usize,
) {
    let _one = one_timing_test_at_a_time();
    watched_import_locked(e, db, file, sel, wait_calls);
}

/// `watched_import` for a caller that already holds the timing lock.
pub fn watched_import_locked(
    e: &Arc<Engine>,
    db: &Path,
    file: &Path,
    sel: GpxSelection,
    wait_calls: usize,
) {
    let here = LatLon {
        lat: 15.4,
        lon: 73.8,
    };
    e.set_boat_gps(true).unwrap();
    e.push_fix(live_fix(here));
    let ticker = Ticker::start(e);
    let done = Arc::new(AtomicBool::new(false));
    let imp = {
        let (e, f, done) = (e.clone(), file.to_path_buf(), done.clone());
        std::thread::spawn(move || {
            let r = e.gpx_import(&f, &sel).map(|_| ());
            done.store(true, Ordering::Relaxed);
            r
        })
    };
    let deadline = Instant::now() + std::time::Duration::from_secs(120);
    while e.import_calls_seen() < wait_calls {
        assert!(Instant::now() < deadline, "the import did not start");
        assert!(!imp.is_finished(), "the import ended early");
        std::thread::yield_now();
    }
    let probe = lock_probe(db.to_path_buf(), done.clone());
    let waiter = write_waiter(db.to_path_buf(), done.clone());
    timed("arm_anchor", || e.arm_anchor(None, 30.0).unwrap());
    let st = timed("mark_mob", || e.mark_mob());
    assert!(matches!(st, MobState::Active(_)));
    timed("push_fix", || e.push_fix(live_fix(here)));
    imp.join().unwrap().unwrap();
    let (writes, failed_twice) = waiter.join().unwrap();
    assert!(writes >= 3, "the waiting writer made only {writes} writes");
    assert!(
        !failed_twice,
        "a writer with a 250 ms wait failed twice in a row"
    );
    let (got, longest) = probe.join().unwrap();
    assert!(got > 0, "the write lock was never free");
    assert!(
        longest.as_millis() < 200,
        "the write lock was held for {longest:?} at a stretch"
    );
    let (worst, ticks) = ticker.finish();
    assert!(ticks >= 3, "only {ticks} ticks ran");
    assert!(worst.as_secs_f64() < 1.0, "a tick took {worst:?}");
    e.tick();
    assert!(matches!(e.mob_state(), MobState::Active(ref a) if a.save_error.is_none()));
}

pub fn db_in(dir: &TempDir) -> PathBuf {
    dir.path().join("data").join("dhruva.sqlite")
}

/// `n` marks as `write_marks_file` makes them, saved straight into the store.
pub fn store_marks(db: &Path, n: usize, name_of: impl Fn(usize) -> String) {
    let mut c = rusqlite::Connection::open(db).unwrap();
    let tx = c.transaction().unwrap();
    {
        let mut ins = tx
            .prepare("INSERT INTO waypoints (id, name, lat, lon) VALUES (?1, ?2, ?3, ?4)")
            .unwrap();
        for i in 0..n {
            ins.execute(rusqlite::params![
                Uuid::from_u128(i as u128 + 1).to_string(),
                name_of(i),
                10.0 + (i / 1000) as f64 * 1e-3,
                70.0 + (i % 1000) as f64 * 1e-4
            ])
            .unwrap();
        }
    }
    tx.commit().unwrap();
}

/// Every row of a big delete or reveal batch costs 40 µs more while its
/// transaction is open (a 5,000-row batch then holds the lock for over
/// 200 ms, as a slow shared CI runner does). The write lock must still never
/// be held near the 250 ms a MOB save waits.
pub struct SlowCpu;

impl SlowCpu {
    pub fn on() -> SlowCpu {
        dhruva_engine::store::set_test_row_cost_ns(40_000);
        SlowCpu
    }
}

impl Drop for SlowCpu {
    fn drop(&mut self) {
        dhruva_engine::store::set_test_row_cost_ns(0);
    }
}

/// A track of `points` points, written straight into the store.
pub fn insert_big_track(db: &Path, id: Uuid, points: usize) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.execute(
        "INSERT INTO tracks (id, name, started, length_nm, points) VALUES (?1, 'huge', '2026-12-20T02:00:00Z', 0.0, ?2)",
        rusqlite::params![id.to_string(), points as i64],
    )
    .unwrap();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut ins = c
            .prepare(
                "INSERT INTO track_points (track_id, lat, lon, time)
                 VALUES (?1, ?2, 73.8, '2026-12-20T02:00:00Z')",
            )
            .unwrap();
        for i in 0..points {
            ins.execute(rusqlite::params![id.to_string(), 15.0 + i as f64 * 1e-7])
                .unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
}

/// `n` marks with 500-byte notes on a 1000 x 100 grid over 10 x 10 degrees.
pub fn insert_many_marks(db: &Path, n: usize) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut ins = c
            .prepare(
                "INSERT INTO waypoints (id, name, lat, lon, sym, note, created)
                 VALUES (?1, ?2, ?3, ?4, 'x', ?5, '2026-12-20T02:00:00Z')",
            )
            .unwrap();
        let note = "n".repeat(500);
        for i in 0..n {
            // A 1000 × 100 grid over 10° × 10°; one mark every 0.01°.
            let lat = 10.0 + (i / 1000 % 100) as f64 * 0.1;
            let lon = 70.0 + (i % 1000) as f64 * 0.01;
            ins.execute(rusqlite::params![
                Uuid::new_v4().to_string(),
                format!("mark {i}"),
                lat,
                lon,
                note
            ])
            .unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
}

/// 100,000 marks with 2,000-byte notes, written straight into the store.
pub fn insert_big_notes_marks(db: &Path) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.execute_batch("BEGIN").unwrap();
    {
        let mut ins = c
            .prepare(
                "INSERT INTO waypoints (id, name, lat, lon, sym, note, created)
                 VALUES (?1, ?2, ?3, 73.8, 'x', ?4, '2026-12-20T02:00:00Z')",
            )
            .unwrap();
        let note = "n".repeat(2_000);
        for i in 0..100_000 {
            ins.execute(rusqlite::params![
                Uuid::new_v4().to_string(),
                format!("mark {i}"),
                15.0 + i as f64 * 1e-6,
                note
            ])
            .unwrap();
        }
    }
    c.execute_batch("COMMIT").unwrap();
}
