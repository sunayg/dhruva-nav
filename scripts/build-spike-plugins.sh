#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Android spike (throwaway): builds the spike guest three times into
# target/spike/: spike-probe.wasm (small), spike-big5.wasm and spike-big10.wasm
# (about 5 MB and 10 MB of generated code, for the compile-time numbers), and
# copies the test plugins the spike also uses.
# Set DHRUVA_BUILD_LOCK_HELD=1 if the caller already holds the build lock.
set -euo pipefail
cd "$(dirname "$0")/.."

lock=(flock /tmp/dhruva-build.lock)
if [ "${DHRUVA_BUILD_LOCK_HELD:-}" = 1 ] || ! command -v flock >/dev/null; then
  lock=()
fi
out=target/spike
rm -rf "$out"
mkdir -p "$out"
build() { # <funcs> <name>
  SPIKE_FUNCS="$1" "${lock[@]}" nice -n 10 env CARGO_BUILD_JOBS=4 \
    cargo build --release --target wasm32-wasip2 --manifest-path plugins/Cargo.toml -p spike-probe
  cp plugins/target/wasm32-wasip2/release/spike_probe.wasm "$out/$2.wasm"
}
build 0 spike-probe
build "${SPIKE_FUNCS_5:-16000}" spike-big5
build "${SPIKE_FUNCS_10:-33000}" spike-big10
ls -l "$out"
