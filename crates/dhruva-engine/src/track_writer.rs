// SPDX-License-Identifier: GPL-3.0-or-later

//! Track points on their way to the main data file.
//!
//! The engine's `core` lock never touches the main file. Code under `core`
//! pushes an op on the [`TrackQueue`] (a short lock of its own, no file) and
//! a writer thread, which has a connection of its own, writes the ops to
//! main in order, up to [`BATCH`] in one transaction. The queue holds at most
//! [`TRACK_QUEUE_MAX`] ops; when it is full, new points are dropped and
//! counted. A start or a stop is never dropped. The writer never takes any
//! engine lock.
//!
//! While main cannot be opened or written (locked, or unavailable), ops stay
//! in the queue and the writer tries again every [`TRACK_RETRY`].

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::model::TrackPoint;
use crate::store::Store;

/// The most ops the queue holds.
pub(crate) const TRACK_QUEUE_MAX: usize = 20_000;
/// The most ops the writer puts in one transaction.
const BATCH: usize = 500;
/// How long the writer waits before trying again after a failure.
const TRACK_RETRY: Duration = Duration::from_secs(10);
/// How long the writer waits for the main file's write lock.
const WRITE_BUSY: Duration = Duration::from_secs(1);
/// While the engine closes: the longest the writer keeps draining, and its
/// wait for the write lock.
const DRAIN_LIMIT: Duration = Duration::from_secs(1);
const DRAIN_BUSY: Duration = Duration::from_millis(100);
/// A dropped point is logged at most this often.
const DROP_LOG_EVERY: Duration = Duration::from_secs(10);

/// One change to the main file's tracks, in the order it was made.
#[derive(Clone, Debug)]
pub(crate) enum TrackOp {
    /// Insert the track row (if it is not there) and make it the recording.
    Start {
        id: Uuid,
        name: String,
        started: DateTime<Utc>,
    },
    /// No track is recording.
    Stop,
    /// No track is recording, if `id` is still the recording one: a stop of
    /// a track that something else has replaced meanwhile changes nothing.
    StopIf(Uuid),
    /// Make a track that exists the recording, in place of any other. No row
    /// is inserted: for one that is not there, nothing is recording, and it
    /// is reported as gone.
    Resume(Uuid),
    Point {
        id: Uuid,
        p: TrackPoint,
    },
}

struct State {
    ops: VecDeque<TrackOp>,
    /// Ops accepted, and ops written; their difference is `ops.len()`.
    pushed: u64,
    applied: u64,
    /// Tracks a point was written for that no longer exist.
    gone: Vec<Uuid>,
    drop_logged_at: Option<Instant>,
    /// Whether the main file may be written, and which "version" of it this
    /// is: the engine bumps `generation` whenever the data slot changes, and
    /// the writer then drops its connection and opens the file again.
    available: bool,
    generation: u64,
    /// The newest generation the writer has seen and let go of its old
    /// connection for.
    acked_generation: u64,
    /// The engine is closing. Set under the lock, so a writer that is about
    /// to wait sees it and does not miss the wake-up.
    stopping: bool,
}

pub(crate) struct TrackQueue {
    state: Mutex<State>,
    /// A new op arrived (or the engine is closing).
    work: Condvar,
    /// The writer finished a batch.
    done: Condvar,
    max: AtomicUsize,
    dropped: AtomicU64,
    retry_ms: AtomicU64,
}

impl TrackQueue {
    pub(crate) fn new() -> TrackQueue {
        TrackQueue {
            state: Mutex::new(State {
                ops: VecDeque::new(),
                pushed: 0,
                applied: 0,
                gone: Vec::new(),
                drop_logged_at: None,
                available: true,
                generation: 0,
                acked_generation: 0,
                stopping: false,
            }),
            work: Condvar::new(),
            done: Condvar::new(),
            max: AtomicUsize::new(TRACK_QUEUE_MAX),
            dropped: AtomicU64::new(0),
            retry_ms: AtomicU64::new(TRACK_RETRY.as_millis() as u64),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queue `op`. False when it was a point and the queue is full: the point
    /// is dropped and counted (logged at most once in 10 s). Never waits for
    /// a file.
    pub(crate) fn push(&self, op: TrackOp) -> bool {
        let mut st = self.state();
        if matches!(op, TrackOp::Point { .. }) && st.ops.len() >= self.max.load(Ordering::Relaxed) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            if st
                .drop_logged_at
                .is_none_or(|t| t.elapsed() >= DROP_LOG_EVERY)
            {
                st.drop_logged_at = Some(Instant::now());
                eprintln!(
                    "dhruva: track points are not reaching the data file; dropping new points ({} so far)",
                    self.dropped.load(Ordering::Relaxed)
                );
            }
            return false;
        }
        st.ops.push_back(op);
        st.pushed += 1;
        drop(st);
        self.work.notify_one();
        true
    }

    /// Points dropped because the queue was full.
    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// A track the writer found deleted while writing a point for it. Each id
    /// is reported once.
    pub(crate) fn take_gone(&self) -> Option<Uuid> {
        self.state().gone.pop()
    }

    pub(crate) fn len(&self) -> usize {
        self.state().ops.len()
    }

    /// Test hook: the most ops the queue holds.
    pub(crate) fn set_max(&self, n: usize) {
        self.max.store(n, Ordering::Relaxed);
    }

    /// Test hook: the writer's wait after a failure.
    pub(crate) fn set_retry(&self, d: Duration) {
        self.retry_ms
            .store(d.as_millis().max(1) as u64, Ordering::Relaxed);
    }

    /// The data slot changed: `available` says whether main may be written.
    /// Every call starts a new generation (returned), so the writer opens
    /// the file again. While unavailable, ops stay queued.
    pub(crate) fn set_available(&self, available: bool) -> u64 {
        let mut st = self.state();
        st.available = available;
        st.generation += 1;
        let g = st.generation;
        drop(st);
        self.work.notify_all();
        g
    }

    /// Wait until the writer has dropped its connection for generation `g`
    /// (or a newer one): it no longer holds the old file. False on timeout
    /// (the writer is busy on the file, or is not running).
    pub(crate) fn wait_released(&self, g: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut st = self.state();
        while st.acked_generation < g {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            st = self
                .done
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    /// Wait until every op accepted so far is written. False on timeout (the
    /// file is busy or unavailable).
    pub(crate) fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut st = self.state();
        let target = st.pushed;
        while st.applied < target {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            st = self
                .done
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    /// Tell the writer the engine is closing, and wake it. The flag is set
    /// under the lock, so a writer that has just looked at its channel and
    /// is about to wait sees it and does not sleep through the wake-up.
    pub(crate) fn wake(&self) {
        self.state().stopping = true;
        self.work.notify_all();
    }

    fn is_stopping(&self) -> bool {
        self.state().stopping
    }

    /// The writer let go of its connection for generation `g`.
    fn ack(&self, g: u64) {
        let mut st = self.state();
        if st.acked_generation < g {
            st.acked_generation = g;
        }
        drop(st);
        self.done.notify_all();
    }

    /// Wait up to `d` after a failure. Ends early when the slot changes
    /// (a generation other than `generation`) or the engine closes; new ops
    /// do not end it, or each point would be a retry.
    fn pause(&self, d: Duration, generation: u64) {
        let deadline = Instant::now() + d;
        let mut st = self.state();
        while st.generation == generation && !st.stopping {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return;
            };
            st = self
                .work
                .wait_timeout(st, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Up to `BATCH` ops from the front, left in the queue, with whether
    /// main may be written and its generation. With `wait`, blocks (up to a
    /// second) while there is nothing to do.
    fn peek_batch(&self, wait: bool) -> (Vec<TrackOp>, bool, u64) {
        let mut st = self.state();
        if wait && !st.stopping && (st.ops.is_empty() || !st.available) {
            st = self
                .work
                .wait_timeout(st, Duration::from_secs(1))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let batch = if st.available {
            st.ops.iter().take(BATCH).cloned().collect()
        } else {
            Vec::new()
        };
        (batch, st.available, st.generation)
    }

    /// `n` ops from the front were written.
    fn applied(&self, n: usize, gone: Vec<Uuid>) {
        let mut st = self.state();
        st.ops.drain(..n);
        st.applied += n as u64;
        for g in gone {
            if !st.gone.contains(&g) {
                st.gone.push(g);
            }
        }
        drop(st);
        self.done.notify_all();
    }

    fn retry(&self) -> Duration {
        Duration::from_millis(self.retry_ms.load(Ordering::Relaxed))
    }
}

/// Start the writer thread. It has a `Store` of its own (opened when first
/// needed) and ends when `stop` is closed, after writing what it can in one
/// second.
pub(crate) fn spawn_writer(
    q: Arc<TrackQueue>,
    db_path: PathBuf,
    stop: Receiver<()>,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("dhruva-tracks".into())
        .spawn(move || writer_loop(&q, &db_path, &stop))
}

fn writer_loop(q: &TrackQueue, db_path: &Path, stop: &Receiver<()>) {
    // `store_gen` 0 is the queue's first generation.
    let mut store: Option<Store> = None;
    let mut store_gen = 0;
    let mut drain_until: Option<Instant> = None;
    loop {
        let stopping = !matches!(stop.try_recv(), Err(TryRecvError::Empty)) || q.is_stopping();
        if stopping {
            let until = *drain_until.get_or_insert_with(|| Instant::now() + DRAIN_LIMIT);
            if q.len() == 0 || Instant::now() >= until {
                break;
            }
            if let Some(s) = &store {
                let _ = s.conn().busy_timeout(DRAIN_BUSY);
            }
        }
        let (batch, available, generation) = q.peek_batch(!stopping);
        if stopping && !available {
            break;
        }
        // The slot changed (a new file, or main back): follow it.
        if generation != store_gen {
            store = None;
            store_gen = generation;
            q.ack(generation);
        }
        if batch.is_empty() {
            continue;
        }
        if store.is_none() {
            // While closing, no new connection is made.
            if stopping {
                break;
            }
            match Store::open_existing(db_path, WRITE_BUSY) {
                Ok(s) => store = Some(s),
                Err(e) => {
                    eprintln!("dhruva: track points not written (will retry): {e}");
                    q.pause(q.retry(), generation);
                    continue;
                }
            }
        }
        let Some(s) = store.as_mut() else { continue };
        match s.apply_track_ops(&batch) {
            Ok(gone) => q.applied(batch.len(), gone),
            Err(e) => {
                if stopping {
                    break;
                }
                eprintln!("dhruva: track points not written (will retry): {e}");
                q.pause(q.retry(), generation);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TrackPoint;
    use chrono::Utc;
    use dhruva_core::LatLon;
    use std::sync::mpsc;

    fn pt(i: usize) -> TrackPoint {
        TrackPoint {
            pos: LatLon {
                lat: 10.0 + i as f64 * 1e-4,
                lon: 70.0,
            },
            time: None,
            segment: 0,
        }
    }

    fn setup() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("dhruva.sqlite");
        drop(crate::store::Store::open(&db).unwrap());
        (dir, db)
    }

    #[test]
    fn keeps_order_across_batches() {
        let (_d, db) = setup();
        let q = Arc::new(TrackQueue::new());
        let id = Uuid::new_v4();
        q.push(TrackOp::Start {
            id,
            name: "T".into(),
            started: Utc::now(),
        });
        for i in 0..1_200 {
            assert!(q.push(TrackOp::Point { id, p: pt(i) }));
        }
        let (tx, rx) = mpsc::channel();
        let h = spawn_writer(q.clone(), db.clone(), rx).unwrap();
        assert!(q.flush(std::time::Duration::from_secs(20)));
        drop(tx);
        q.wake();
        h.join().unwrap();
        let s = crate::store::Store::open(&db).unwrap();
        let t = s.get_track(id).unwrap();
        assert_eq!(t.points.len(), 1_200);
        assert!(t.points.windows(2).all(|w| w[0].pos.lat < w[1].pos.lat));
        assert_eq!(
            s.get_setting("recording_track").unwrap(),
            Some(id.to_string())
        );
    }

    #[test]
    fn full_queue_drops_new_and_counts() {
        let q = TrackQueue::new();
        q.set_max(3);
        let id = Uuid::new_v4();
        for i in 0..3 {
            assert!(q.push(TrackOp::Point { id, p: pt(i) }));
        }
        assert!(!q.push(TrackOp::Point { id, p: pt(3) }));
        assert!(!q.push(TrackOp::Point { id, p: pt(4) }));
        assert_eq!(q.dropped(), 2);
        // A start or stop is never dropped: its points would be orphans.
        assert!(q.push(TrackOp::Stop));
        assert_eq!(q.len(), 4);
    }

    #[test]
    fn deleted_track_reported_by_take_gone() {
        let (_d, db) = setup();
        let q = Arc::new(TrackQueue::new());
        let gone = Uuid::new_v4();
        q.push(TrackOp::Point { id: gone, p: pt(0) });
        q.push(TrackOp::Point { id: gone, p: pt(1) });
        let (tx, rx) = mpsc::channel();
        let h = spawn_writer(q.clone(), db, rx).unwrap();
        assert!(q.flush(std::time::Duration::from_secs(20)));
        assert_eq!(q.take_gone(), Some(gone));
        assert_eq!(q.take_gone(), None, "reported once");
        drop(tx);
        q.wake();
        h.join().unwrap();
    }

    fn start_op(id: Uuid) -> TrackOp {
        TrackOp::Start {
            id,
            name: "T".into(),
            started: Utc::now(),
        }
    }

    #[test]
    fn unavailable_keeps_ops_queued_until_available() {
        let (_d, db) = setup();
        let q = Arc::new(TrackQueue::new());
        q.set_available(false);
        let id = Uuid::new_v4();
        q.push(start_op(id));
        q.push(TrackOp::Point { id, p: pt(0) });
        let (tx, rx) = mpsc::channel();
        let h = spawn_writer(q.clone(), db.clone(), rx).unwrap();
        assert!(!q.flush(std::time::Duration::from_millis(400)));
        assert_eq!(q.len(), 2, "kept in the queue");
        let s = crate::store::Store::open(&db).unwrap();
        assert!(s.list_tracks().unwrap().is_empty(), "nothing written");
        q.set_available(true);
        assert!(q.flush(std::time::Duration::from_secs(20)));
        assert_eq!(s.get_track(id).unwrap().points.len(), 1);
        drop(tx);
        q.wake();
        h.join().unwrap();
    }

    #[test]
    fn new_generation_reopens_the_file() {
        let (d, db) = setup();
        let q = Arc::new(TrackQueue::new());
        let (tx, rx) = mpsc::channel();
        let h = spawn_writer(q.clone(), db.clone(), rx).unwrap();
        let first = Uuid::new_v4();
        q.push(start_op(first));
        assert!(q.flush(std::time::Duration::from_secs(20)));
        // The file is moved aside and a new one made, as "start a new data
        // file" does; the writer must follow the slot, not the old file.
        q.set_available(false);
        let old = d.path().join("old.sqlite");
        for ext in ["", "-wal", "-shm"] {
            let from = std::path::PathBuf::from(format!("{}{ext}", db.display()));
            if from.exists() {
                std::fs::rename(&from, format!("{}{ext}", old.display())).unwrap();
            }
        }
        drop(crate::store::Store::open(&db).unwrap());
        q.set_available(true);
        let second = Uuid::new_v4();
        q.push(start_op(second));
        q.push(TrackOp::Point {
            id: second,
            p: pt(0),
        });
        assert!(q.flush(std::time::Duration::from_secs(20)));
        let new = crate::store::Store::open(&db).unwrap();
        assert_eq!(new.get_track(second).unwrap().points.len(), 1);
        let old = crate::store::Store::open(&old).unwrap();
        assert!(old.get_track(second).is_err(), "the old file is left alone");
        drop(tx);
        q.wake();
        h.join().unwrap();
    }

    #[test]
    fn idle_writer_stops_at_once() {
        // The stop signal and the wake-up can cross: a writer that has just
        // looked at the channel must not wait a second for the wake-up.
        let (_d, db) = setup();
        for _ in 0..50 {
            let q = Arc::new(TrackQueue::new());
            let (tx, rx) = mpsc::channel();
            let h = spawn_writer(q.clone(), db.clone(), rx).unwrap();
            drop(tx);
            q.wake();
            let t = Instant::now();
            h.join().unwrap();
            assert!(
                t.elapsed() < Duration::from_millis(500),
                "{:?}",
                t.elapsed()
            );
        }
    }

    #[test]
    fn writer_lets_go_of_the_file_when_the_slot_goes() {
        let (_d, db) = setup();
        let q = Arc::new(TrackQueue::new());
        let (tx, rx) = mpsc::channel();
        let h = spawn_writer(q.clone(), db, rx).unwrap();
        q.push(start_op(Uuid::new_v4()));
        assert!(q.flush(Duration::from_secs(20)));
        let g = q.set_available(false);
        assert!(q.wait_released(g, Duration::from_secs(2)), "acknowledged");
        drop(tx);
        q.wake();
        h.join().unwrap();
    }

    #[test]
    fn release_is_not_acknowledged_without_a_writer() {
        let q = TrackQueue::new();
        let g = q.set_available(false);
        assert!(!q.wait_released(g, Duration::from_millis(50)));
    }

    #[test]
    fn writer_never_creates_main() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("dhruva.sqlite");
        let q = Arc::new(TrackQueue::new());
        q.push(start_op(Uuid::new_v4()));
        let (tx, rx) = mpsc::channel();
        let h = spawn_writer(q.clone(), db.clone(), rx).unwrap();
        assert!(!q.flush(std::time::Duration::from_millis(400)));
        assert!(!db.exists(), "main is made by the engine only");
        drop(tx);
        q.wake();
        h.join().unwrap();
    }
}
