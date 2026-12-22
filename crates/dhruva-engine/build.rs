// SPDX-License-Identifier: GPL-3.0-or-later

//! Builds the list of project plugin keys the app ships.
//!
//! Every `*.pub` file in `assets/plugin-keys/` is an active key and every
//! `*.pub.revoked` file a revoked one. The files are compiled into the
//! engine with `include_str!`; `src/plugins/package.rs` reads them.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let dir = manifest.join("assets/plugin-keys");
    println!("cargo:rerun-if-changed=assets/plugin-keys");
    let mut found: Vec<(String, PathBuf, bool)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let revoked = if name.ends_with(".pub.revoked") {
                true
            } else if name.ends_with(".pub") {
                false
            } else {
                continue;
            };
            found.push((name, e.path(), revoked));
        }
    }
    found.sort();
    let mut out = String::from("const SHIPPED_PROJECT_KEYS: &[(&str, bool)] = &[\n");
    for (_, path, revoked) in &found {
        // `{:?}` quotes and escapes the path as a Rust string.
        let _ = writeln!(
            out,
            "    (include_str!({:?}), {revoked}),",
            path.to_string_lossy()
        );
    }
    out.push_str("];\n");
    let target =
        PathBuf::from(std::env::var_os("OUT_DIR").expect("out dir")).join("project_keys.rs");
    std::fs::write(target, out).expect("write project_keys.rs");
}
