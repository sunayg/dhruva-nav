// SPDX-License-Identifier: Apache-2.0 OR MIT
fn main() {
    // Android 16 KB pages: every LOAD segment of the host library is aligned
    // to 16 KB. (Set here, not through RUSTFLAGS, so the bridge build and
    // the Wasmtime build share one cargo fingerprint.) Only for Android and
    // only for the cdylib.
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg-cdylib=-Wl,-z,max-page-size=16384");
    }
}
