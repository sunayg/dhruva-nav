// SPDX-License-Identifier: GPL-3.0-or-later

//! Regression: an `.xz` whose first LZMA2 chunk declares 4 KiB but hides
//! ~64 KiB of further chunks (about 175 x 2 MiB) inside its packed bytes, so
//! a scan of the chunk headers sees almost nothing. Made with a script from
//! the xz format spec; it holds no chart data. Alone in this binary.

#[path = "support/counting_alloc.rs"]
mod counting_alloc;

use counting_alloc::{Counting, peak_during};
use dhruva_cm93::{MAX_CELL_BYTES, read_cell_file};

#[global_allocator]
static A: Counting = Counting;

#[test]
fn hidden_chunk_bomb_is_refused_with_bounded_memory() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("bomb.xz");
    std::fs::write(&p, include_bytes!("data/bomb_hidden_chunks.xz")).unwrap();

    let (r, used) = peak_during(|| read_cell_file(&p));
    assert!(r.is_err(), "the bomb must be refused");
    // Cap, plus one buffer: this file's 1 MiB dictionary and 64 KiB reads,
    // with 2 MiB to spare.
    let limit = MAX_CELL_BYTES as usize + (4 << 20);
    assert!(used <= limit, "peak {used} over {limit}");
}
