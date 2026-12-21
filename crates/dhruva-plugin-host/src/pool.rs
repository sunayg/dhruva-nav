// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The worker pool: runs plugin calls, one at a time per plugin, several
//! plugins at once. One worker is always kept for quick calls, so a job (no
//! deadline) never makes another plugin's quick call wait.

use crate::store::lock;
use dhruva_plugin_protocol::{CallId, PluginId};
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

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
    pub run: Box<dyn FnOnce() + Send>,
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
}

struct Inner {
    st: Mutex<State>,
    cv: Condvar,
    max_jobs: usize,
}

pub struct Pool {
    inner: Arc<Inner>,
    threads: Vec<JoinHandle<()>>,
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
            }),
            cv: Condvar::new(),
            max_jobs: (workers - 1).max(1),
        });
        let mut threads = Vec::new();
        for n in 0..workers {
            let for_worker = inner.clone();
            let t = std::thread::Builder::new()
                .name(format!("dhruva-host-worker-{n}"))
                .stack_size(WORKER_STACK_BYTES)
                .spawn(move || worker_loop(&for_worker));
            match t {
                Ok(t) => threads.push(t),
                Err(e) => {
                    let pool = Pool { inner, threads };
                    pool.shutdown();
                    return Err(e);
                }
            }
        }
        Ok(Pool { inner, threads })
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
    /// to end soon (the host sets its closing flag first). Joins every thread.
    pub fn shutdown(self) {
        {
            let mut st = lock(&self.inner.st);
            st.stop = true;
            st.slots.clear();
        }
        self.inner.cv.notify_all();
        for t in self.threads {
            let _ = t.join();
        }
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

fn worker_loop(inner: &Inner) {
    loop {
        let (plugin, class, task) = {
            let mut st = lock(&inner.st);
            loop {
                if st.stop {
                    return;
                }
                if let Some(p) = st.pick(inner.max_jobs) {
                    break p;
                }
                st = inner.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        // A bug in the host must not take the worker (and the plugin's slot)
        // with it.
        let _ = catch_unwind(AssertUnwindSafe(task.run));
        let mut st = lock(&inner.st);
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
