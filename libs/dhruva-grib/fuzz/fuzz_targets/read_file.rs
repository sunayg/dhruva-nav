// SPDX-License-Identifier: GPL-3.0-or-later

#![no_main]

use libfuzzer_sys::fuzz_target;

// `read_file` must never panic, whatever the bytes are. What it returns must
// also hold together: each Field has one grid per step, of the right size.
fuzz_target!(|data: &[u8]| {
    let r = grib::read_file(data);
    for f in &r.fields {
        assert_eq!(f.valid_ms.len(), f.grids.len());
        let per = (f.columns as usize) * (f.rows as usize) * if f.vector { 2 } else { 1 };
        assert!(f.grids.iter().all(|g| g.len() == per));
        assert!(f.lon_west >= -180.0 && f.lon_east <= 180.0);
    }
});
