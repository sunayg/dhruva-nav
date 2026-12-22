// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The worker pool: runs plugin calls, one at a time per plugin, several
//! plugins at once. One worker is always kept for quick calls, so a job (no
//! deadline) never makes another plugin's quick call wait.
//!
//! A worker can end up inside host code that no epoch tick reaches (a hung
//! file system, say). The watchdog ([`Watch::pass`]) gives up on such a
//! worker: its slot is freed, a new worker takes its place, and the stuck
//! thread is left behind (at most [`crate::MAX_ABANDONED`] of them; past that
//! the host ends and the engine restarts it).

use crate::store::{PluginShared, lock};
use dhruva_plugin_protocol::{CallId, PluginId};
use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Calls one plugin may have waiting. The engine keeps its own, smaller
/// queue; this only stops a runaway sender from growing host memory.
pub const MAX_QUEUED_PER_PLUGIN: usize = 256;

/// Stack of a worker thread: more than the 1 MiB Wasmtime gives wasm, so the
/// guard of a stack overflow is hit inside wasm, never inside the host.
pub const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    /// Loads, events, UI actions, commands: any worker may run them.
    Quick,
    /// Jobs: at most `workers - 1` run at once.
    Job,
}

pub struct Task {
    pub class: Class,
    pub job: Option<u64>,
    pub call: Option<CallId>,
    /// A load (answered with `Loaded` or `LoadFailed`, not `CallDone`).
    pub load: bool,
    /// The plugin, for the watchdog.
    pub shared: Option<Arc<PluginShared>>,
    pub run: Box<dyn FnOnce() + Send>,
}

/// What a worker is running now.
struct Running {
    plugin: PluginId,
    class: Class,
    call: Option<CallId>,
    load: bool,
    shared: Option<Arc<PluginShared>>,
}

/// A worker the watchdog gave up on: the engine still has to be told.
pub struct Abandoned {
    pub plugin: PluginId,
    pub call: Option<CallId>,
    pub load: bool,
    /// The plugin was already unloaded: no fault, just the answer.
    pub was_dead: bool,
}

struct Slot {
    running: bool,
    queue: VecDeque<(u64, Task)>,
}

struct State {
    slots: HashMap<PluginId, Slot>,
    seq: u64,
    jobs_running: usize,
    stop: bool,
    /// Worker number -> what it runs now.
    running: HashMap<usize, Running>,
    /// Workers given up on (their threads are left behind).
    abandoned: HashSet<usize>,
    next_worker: usize,
}

struct Inner {
    st: Mutex<State>,
    cv: Condvar,
    max_jobs: usize,
    threads: Mutex<Vec<(usize, JoinHandle<()>)>>,
}

pub struct Pool {
    inner: Arc<Inner>,
}

/// The watchdog's view of the pool.
#[derive(Clone)]
pub struct Watch {
    inner: Arc<Inner>,
}

fn spawn_worker(inner: &Arc<Inner>) -> std::io::Result<()> {
    let n = {
        let mut st = lock(&inner.st);
        st.next_worker += 1;
        st.next_worker
    };
    let for_worker = inner.clone();
    let t = std::thread::Builder::new()
        .name(format!("dhruva-host-worker-{n}"))
        .stack_size(WORKER_STACK_BYTES)
        .spawn(move || worker_loop(&for_worker, n))?;
    lock(&inner.threads).push((n, t));
    Ok(())
}

impl Pool {
    /// `workers` threads (at least 1). Jobs may use all but one of them.
    pub fn start(workers: usize) -> std::io::Result<Pool> {
        let workers = workers.max(1);
        let inner = Arc::new(Inner {
            st: Mutex::new(State {
                slots: HashMap::new(),
                seq: 0,
                jobs_running: 0,
                stop: false,
                running: HashMap::new(),
                abandoned: HashSet::new(),
                next_worker: 0,
            }),
            cv: Condvar::new(),
            max_jobs: (workers - 1).max(1),
            threads: Mutex::new(Vec::new()),
        });
        let pool = Pool { inner };
        for _ in 0..workers {
            if let Err(e) = spawn_worker(&pool.inner) {
                pool.shutdown();
                return Err(e);
            }
        }
        Ok(pool)
    }

    pub fn watch(&self) -> Watch {
        Watch {
            inner: self.inner.clone(),
        }
    }

    /// Queue a task behind the plugin's earlier ones. Gives the task back if
    /// the queue is full or the pool is stopping.
    pub fn submit(&self, plugin: &PluginId, task: Task) -> Result<(), Box<Task>> {
        let mut st = lock(&self.inner.st);
        if st.stop {
            return Err(Box::new(task));
        }
        st.seq += 1;
        let seq = st.seq;
        let slot = st.slots.entry(plugin.clone()).or_insert_with(|| Slot {
            running: false,
            queue: VecDeque::new(),
        });
        if slot.queue.len() >= MAX_QUEUED_PER_PLUGIN {
            return Err(Box::new(task));
        }
        slot.queue.push_back((seq, task));
        drop(st);
        self.inner.cv.notify_one();
        Ok(())
    }

    /// Take a job that has not started out of the queue; its call id.
    pub fn cancel_queued_job(&self, plugin: &PluginId, job: u64) -> Option<Option<CallId>> {
        let mut st = lock(&self.inner.st);
        let slot = st.slots.get_mut(plugin)?;
        let at = slot.queue.iter().position(|(_, t)| t.job == Some(job))?;
        slot.queue.remove(at).map(|(_, t)| t.call)
    }

    /// Drop everything queued for a plugin; the call ids of the dropped
    /// calls, so the caller can answer them.
    pub fn drop_queued(&self, plugin: &PluginId) -> Vec<CallId> {
        let mut st = lock(&self.inner.st);
        match st.slots.get_mut(plugin) {
            Some(slot) => slot.queue.drain(..).filter_map(|(_, t)| t.call).collect(),
            None => Vec::new(),
        }
    }

    /// Stop the workers: queued tasks are dropped, running ones are expected
    /// to end soon (the host sets its closing flag first). Joins the workers
    /// that end; one that is stuck in host code is left behind after a short
    /// wait, as are the ones the watchdog gave up on.
    pub fn shutdown(self) {
        let given_up = {
            let mut st = lock(&self.inner.st);
            st.stop = true;
            st.slots.clear();
            st.abandoned.clone()
        };
        self.inner.cv.notify_all();
        let end = Instant::now() + SHUTDOWN_WAIT;
        let threads = std::mem::take(&mut *lock(&self.inner.threads));
        for (n, t) in threads {
            if given_up.contains(&n) {
                continue;
            }
            while !t.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// How long `shutdown` waits for workers that have not given up.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

impl Watch {
    /// Look for workers stuck in host code: running a plugin's call past its
    /// deadline (or cancel grace, or unload) by more than `grace`. Each one
    /// is taken out of the pool (slot freed, plugin marked dead and
    /// abandoned) and a new worker starts in its place. The second value is
    /// true when more than `max_abandoned` workers have been given up on.
    pub fn pass(
        &self,
        now: Duration,
        grace: Duration,
        max_abandoned: usize,
    ) -> (Vec<Abandoned>, bool) {
        let mut found = Vec::new();
        let mut over = false;
        let mut replacements = 0;
        {
            let mut st = lock(&self.inner.st);
            if st.stop {
                return (found, false);
            }
            let hit: Vec<usize> = st
                .running
                .iter()
                .filter(|(_, r)| {
                    r.shared
                        .as_ref()
                        .and_then(|s| s.stuck_after(grace))
                        .is_some_and(|t| now >= t)
                })
                .map(|(n, _)| *n)
                .collect();
            for n in hit {
                let Some(r) = st.running.remove(&n) else {
                    continue;
                };
                st.abandoned.insert(n);
                if r.class == Class::Job {
                    st.jobs_running -= 1;
                }
                if let Some(slot) = st.slots.get_mut(&r.plugin) {
                    slot.running = false;
                    if slot.queue.is_empty() {
                        st.slots.remove(&r.plugin);
                    }
                }
                let was_dead = r.shared.as_ref().is_some_and(|s| s.is_dead());
                if let Some(s) = &r.shared {
                    // Before the lock is gone: a worker that returns now
                    // finds the answer already given.
                    s.kill(now);
                    s.abandon();
                }
                if st.abandoned.len() > max_abandoned {
                    over = true;
                } else {
                    replacements += 1;
                }
                found.push(Abandoned {
                    plugin: r.plugin,
                    call: r.call,
                    load: r.load,
                    was_dead,
                });
            }
        }
        for _ in 0..replacements {
            if spawn_worker(&self.inner).is_err() {
                over = true;
            }
        }
        if !found.is_empty() {
            // The freed slots may let queued calls run.
            self.inner.cv.notify_all();
        }
        (found, over)
    }
}

impl State {
    /// The runnable task that has waited longest.
    fn pick(&mut self, max_jobs: usize) -> Option<(PluginId, Class, Task)> {
        let jobs_full = self.jobs_running >= max_jobs;
        let key = self
            .slots
            .iter()
            .filter(|(_, s)| !s.running)
            .filter_map(|(k, s)| s.queue.front().map(|(seq, t)| (k, *seq, t.class)))
            .filter(|(_, _, class)| *class == Class::Quick || !jobs_full)
            .min_by_key(|(_, seq, _)| *seq)
            .map(|(k, _, _)| k.clone())?;
        let slot = self.slots.get_mut(&key)?;
        let (_, task) = slot.queue.pop_front()?;
        slot.running = true;
        if task.class == Class::Job {
            self.jobs_running += 1;
        }
        let class = task.class;
        Some((key, class, task))
    }
}

fn worker_loop(inner: &Inner, me: usize) {
    loop {
        let (plugin, class, task) = {
            let mut st = lock(&inner.st);
            loop {
                if st.stop {
                    return;
                }
                if let Some(p) = st.pick(inner.max_jobs) {
                    st.running.insert(
                        me,
                        Running {
                            plugin: p.0.clone(),
                            class: p.1,
                            call: p.2.call,
                            load: p.2.load,
                            shared: p.2.shared.clone(),
                        },
                    );
                    break p;
                }
                st = inner.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        // A bug in the host must not take the worker (and the plugin's slot)
        // with it.
        let _ = catch_unwind(AssertUnwindSafe(task.run));
        let mut st = lock(&inner.st);
        if st.running.remove(&me).is_none() {
            // The watchdog gave up on this worker and did the bookkeeping;
            // a new worker has its place.
            return;
        }
        if class == Class::Job {
            st.jobs_running -= 1;
        }
        if let Some(slot) = st.slots.get_mut(&plugin) {
            slot.running = false;
            if slot.queue.is_empty() {
                st.slots.remove(&plugin);
            }
        }
        drop(st);
        // A slot freed and a job slot freed: either may let others run.
        inner.cv.notify_all();
    }
}
