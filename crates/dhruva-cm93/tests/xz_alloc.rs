// SPDX-License-Identifier: GPL-3.0-or-later

//! Peak memory of reading an oversize `.xz`. Alone in this binary: it swaps
//! the global allocator, and nothing else may run beside it.

use dhruva_cm93::{Cm93Error, MAX_CELL_BYTES, read_cell_file};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

struct Counting;
static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = CURRENT.fetch_add(l.size(), SeqCst) + l.size();
            PEAK.fetch_max(now, SeqCst);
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
                let now = CURRENT.fetch_add(new - l.size(), SeqCst) + new - l.size();
                PEAK.fetch_max(now, SeqCst);
            } else {
                CURRENT.fetch_sub(l.size() - new, SeqCst);
            }
        }
        q
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn oversize_xz_stays_under_cap_plus_one_buffer() {
    // 64 MiB of zeros, packed by the `xz` tool to about 10 KiB. (lzma-rs
    // only stores, so it cannot make this file.)
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.xz");
    std::fs::write(&p, include_bytes!("data/zeros_64mib.xz")).unwrap();

    let base = CURRENT.load(SeqCst);
    PEAK.store(base, SeqCst);
    let r = read_cell_file(&p);
    assert!(matches!(r, Err(Cm93Error::TooBig(_))));
    let used = PEAK.load(SeqCst) - base;
    // lzma-rs holds a whole block in memory and has no limit of its own, so
    // the reader reads the chunk headers first and refuses a bomb before
    // inflating anything: the peak is far under the cap plus one buffer.
    let limit = (MAX_CELL_BYTES as usize) + (1 << 20);
    assert!(used <= limit, "peak {used} over {limit}");
    // And it never inflated all 64 MiB.
    assert!(used < 1 << 20, "peak {used}");
}
