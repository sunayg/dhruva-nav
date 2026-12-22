// SPDX-License-Identifier: Apache-2.0 OR MIT
fn main() {
    // 16 KB page builds (spike item 11). Only for Android targets: the
    // host-target check must not need the flag.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg=-Wl,-z,max-page-size=16384");
    }
}
