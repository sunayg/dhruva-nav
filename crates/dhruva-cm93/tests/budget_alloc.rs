// SPDX-License-Identifier: GPL-3.0-or-later

//! One long edge referenced 65,535 times by one area would expand a
//! 400 KB file to billions of points. It must be refused quickly and
//! without allocating for the expansion. Alone in this binary (one test):
//! it swaps the global allocator.
//!
//! The allocator counts live bytes while the cell is read. Past
//! `LIMIT_BYTES` it stops the test at once with a message, so a reader
//! without a budget fails here, long before memory grows.

#[path = "support/cm93_writer.rs"]
mod cm93_writer;

use cm93_writer::CellWriter;
use dhruva_cm93::{Cm93Error, Dictionary, Level, ReadContext, read_cell};
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// The most the read may hold above what was live before it.
const LIMIT_BYTES: usize = 64 << 20;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static ARMED: AtomicBool = AtomicBool::new(false);

struct Tripwire;

fn grew(by: usize) {
    let now = CURRENT.fetch_add(by, SeqCst) + by;
    PEAK.fetch_max(now, SeqCst);
    if ARMED.load(SeqCst) && now.saturating_sub(BASE.load(SeqCst)) > LIMIT_BYTES {
        ARMED.store(false, SeqCst);
        // No allocation from here: a fixed message, then out.
        let _ = std::io::stderr()
            .write_all(b"\nFAILED: reading the cell allocated over 64 MiB (no point budget)\n");
        std::process::exit(101);
    }
}

unsafe impl GlobalAlloc for Tripwire {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            grew(l.size());
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            grew(l.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        CURRENT.fetch_sub(l.size(), SeqCst);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            if new >= l.size() {
                grew(new - l.size());
            } else {
                CURRENT.fetch_sub(l.size() - new, SeqCst);
            }
        }
        q
    }
}

#[global_allocator]
static A: Tripwire = Tripwire;

const DEPARE: u8 = 3;
const INDEX: u32 = 4_200_300;

#[test]
fn edge_reused_65535_times_is_corrupt() {
    let mut w = CellWriter::new('E', INDEX as i32);
    // An open edge: it never closes a ring, so every reference adds all
    // of its points again.
    let pts: Vec<(u16, u16)> = (0..65535u32).map(|i| (i as u16, (i / 2) as u16)).collect();
    let e = w.edge(&pts);
    let mut payload = 65535u16.to_le_bytes().to_vec();
    for _ in 0..65535 {
        payload.extend_from_slice(&e.to_le_bytes());
    }
    w.object(DEPARE, 4, &payload, &[]);
    let raw = w.raw();
    assert!(raw.len() < 500_000, "file is {} bytes", raw.len());

    let d =
        Dictionary::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/dict")).unwrap();
    let none = |_: &str| (0.0, 0.0);
    let ctx = ReadContext {
        dict: &d,
        level: Level::E,
        cell_index: INDEX,
        subcell: 'A',
        set_id: "set",
        offsets: &none,
    };
    let t = Instant::now();
    let base = CURRENT.load(SeqCst);
    BASE.store(base, SeqCst);
    PEAK.store(base, SeqCst);
    ARMED.store(true, SeqCst);
    let r = read_cell(&raw, &ctx).map(|_| ());
    ARMED.store(false, SeqCst);
    let used = PEAK.load(SeqCst) - base;
    let took = t.elapsed();
    assert!(matches!(r, Err(Cm93Error::Corrupt(_))), "{r:?}");
    assert!(used < LIMIT_BYTES, "peak {used} bytes");
    assert!(took < Duration::from_secs(5), "took {took:?}");
}
