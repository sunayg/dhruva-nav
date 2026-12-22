// SPDX-License-Identifier: Apache-2.0 OR MIT
//! Writes `$OUT_DIR/big.rs`: `SPIKE_FUNCS` (default 0) distinct small functions
//! and `big(i, x)`, which calls the i-th. Only used to make a 5 MB or 10 MB
//! component for the compile-time measurement (spike item 12).

use std::fmt::Write as _;

fn main() {
    println!("cargo:rerun-if-env-changed=SPIKE_FUNCS");
    let n: u64 = std::env::var("SPIKE_FUNCS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut s = String::new();
    // A small deterministic generator, so every build is the same.
    let mut z: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        z ^= z << 13;
        z ^= z >> 7;
        z ^= z << 17;
        z
    };
    for i in 0..n {
        let _ = writeln!(s, "#[inline(never)] fn f{i}(x: u64) -> u64 {{");
        let _ = writeln!(s, "    let mut a = x ^ {}u64;", next());
        for _ in 0..10 {
            let _ = writeln!(
                s,
                "    a = a.wrapping_mul({}u64).rotate_left({}) ^ (a >> {});",
                next() | 1,
                next() % 63 + 1,
                next() % 63 + 1
            );
        }
        let _ = writeln!(s, "    a\n}}");
    }
    let _ = writeln!(s, "pub const FUNCS: u64 = {n};");
    let _ = writeln!(s, "pub fn big(i: u64, x: u64) -> u64 {{\n    match i {{");
    for i in 0..n {
        let _ = writeln!(s, "        {i} => f{i}(x),");
    }
    let _ = writeln!(s, "        _ => x,\n    }}\n}}");
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(format!("{out}/big.rs"), s).expect("write big.rs");
}
