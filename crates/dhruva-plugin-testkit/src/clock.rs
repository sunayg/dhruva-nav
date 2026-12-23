// SPDX-License-Identifier: Apache-2.0 OR MIT
//! A fake clock. A plugin has no clock import: it learns the time from the
//! `utc-ms` of a fix. The kit stamps fixes, notices and drafts with this
//! clock, which only moves when the test moves it.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// UTC milliseconds since 1970 that stands still until you move it. Clones
/// share the time.
#[derive(Debug, Clone)]
pub struct FakeClock(Arc<AtomicI64>);

impl FakeClock {
    /// Starts at 2026-01-01T00:00:00Z.
    pub fn new() -> FakeClock {
        FakeClock::at_utc_ms(1_767_225_600_000)
    }

    pub fn at_utc_ms(ms: i64) -> FakeClock {
        FakeClock(Arc::new(AtomicI64::new(ms)))
    }

    pub fn utc_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    pub fn set_utc_ms(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }

    pub fn advance_ms(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }

    pub fn advance_secs(&self, s: i64) {
        self.advance_ms(s * 1000);
    }
}

impl Default for FakeClock {
    fn default() -> FakeClock {
        FakeClock::new()
    }
}
