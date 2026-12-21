// SPDX-License-Identifier: GPL-3.0-or-later
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Any result is fine; a panic or an abort is a bug.
    let _ = dhruva_tides::parse_bytes("fuzz.tcd", data);
});
