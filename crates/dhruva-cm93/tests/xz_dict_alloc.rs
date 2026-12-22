// SPDX-License-Identifier: GPL-3.0-or-later

//! An `.xz` that declares a 1.5 GiB LZMA2 dictionary is refused before the
//! decoder allocates it. Alone in this binary.

#[path = "support/counting_alloc.rs"]
mod counting_alloc;

use counting_alloc::{Counting, peak_during};
use dhruva_cm93::{Cm93Error, read_cell_file};

#[global_allocator]
static A: Counting = Counting;

#[test]
fn huge_dictionary_is_refused_without_allocating_it() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("dict.xz");
    std::fs::write(&p, include_bytes!("data/dict_1_5gib.xz")).unwrap();

    let (r, used) = peak_during(|| read_cell_file(&p));
    assert!(
        matches!(&r, Err(Cm93Error::Corrupt(m)) if m.contains("memory")),
        "{r:?}"
    );
    assert!(used < 4 << 20, "peak {used}");
}
