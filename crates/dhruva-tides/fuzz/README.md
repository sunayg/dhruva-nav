<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# TCD fuzz target

Feeds random bytes to `dhruva_tides::parse_bytes`. It must return, never
panic or run out of memory. Needs `cargo install cargo-fuzz` and a nightly
toolchain. CI does not run it.

```sh
cd crates/dhruva-tides/fuzz
mkdir -p corpus/tcd
cp ../data/ticon/ticon-europe-global.tcd corpus/tcd/   # a good first input
cargo +nightly fuzz run tcd
```

`tests/ticon.rs::parse_bytes_never_panics` is the check that runs in CI.
