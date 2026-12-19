// SPDX-License-Identifier: GPL-3.0-or-later

//! Open files shared by all charts. A chart keeps only its path and asks
//! here for a handle when it reads; the least recently used handles are
//! closed beyond a fixed number, so a folder of thousands of charts cannot
//! use up the process's file descriptors.

use crate::error::ChartError;
use lru::LruCache;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Open KAP files kept by all BSB charts together.
pub(crate) const BSB_FILES: usize = 48;
/// Open MBTiles databases kept by all MBTiles charts together.
pub(crate) const MBTILES_DBS: usize = 16;

/// A process-wide id for one opened chart (a path can be opened again by a
/// rescan, so the path is not a key).
pub(crate) fn next_chart_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Lock, recovering from a poisoned mutex: a panic while one chart was
/// drawing must not break every other chart.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// At most `cap` open handles, keyed by chart id. A handle evicted while a
/// reader still uses it closes when that reader lets go.
pub(crate) struct HandlePool<T> {
    handles: Mutex<LruCache<u64, Arc<Mutex<T>>>>,
}

impl<T> HandlePool<T> {
    pub(crate) fn new(cap: usize) -> Self {
        HandlePool {
            handles: Mutex::new(LruCache::new(
                NonZeroUsize::new(cap).expect("non-zero pool"),
            )),
        }
    }

    /// The handle for chart `id`, opened with `open` if it is not open.
    /// The pool lock is not held while opening or while the caller reads.
    pub(crate) fn get(
        &self,
        id: u64,
        open: impl FnOnce() -> Result<T, ChartError>,
    ) -> Result<Arc<Mutex<T>>, ChartError> {
        if let Some(h) = lock(&self.handles).get(&id) {
            return Ok(Arc::clone(h));
        }
        let h = Arc::new(Mutex::new(open()?));
        let mut pool = lock(&self.handles);
        // Another thread may have opened it meanwhile: share one handle.
        if let Some(existing) = pool.get(&id) {
            return Ok(Arc::clone(existing));
        }
        let evicted = pool.push(id, Arc::clone(&h));
        drop(pool);
        drop(evicted); // closes outside the pool lock
        Ok(h)
    }

    /// Hand a handle back (the chart is going away).
    pub(crate) fn remove(&self, id: u64) {
        let h = lock(&self.handles).pop(&id);
        drop(h);
    }
}
