// SPDX-License-Identifier: GPL-3.0-or-later

//! Peak memory of reading an oversize `.xz`. Alone in this binary (one
//! test): it swaps the global allocator.

#[path = "support/counting_alloc.rs"]
mod counting_alloc;

use counting_alloc::{Counting, peak_during};
use dhruva_cm93::{Cm93Error, MAX_CELL_BYTES, read_cell_file};

#[global_allocator]
static A: Counting = Counting;

#[test]
fn oversize_xz_stays_under_cap_plus_one_buffer() {
    // 64 MiB of zeros, packed by the `xz` tool to about 10 KiB.
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.xz");
    std::fs::write(&p, include_bytes!("data/zeros_64mib.xz")).unwrap();

    let (r, used) = peak_during(|| read_cell_file(&p));
    assert!(matches!(r, Err(Cm93Error::TooBig(_))), "{r:?}");
    // The output is cut at the cap, and the decoder holds its 8 MiB
    // dictionary (this file's) plus small buffers: cap plus 12 MiB.
    let limit = MAX_CELL_BYTES as usize + (12 << 20);
    assert!(used <= limit, "peak {used} over {limit}");
}
