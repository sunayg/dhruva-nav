#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Builds the sample and test plugins (plugins/) as WebAssembly components and
# copies each to target/plugins/<name>.wasm.
# Takes the build lock /tmp/dhruva-build.lock itself. If the caller already
# holds it (flock is not re-entrant, so the inner one would wait forever), set
# DHRUVA_BUILD_LOCK_HELD=1 and the script skips its own flock.
# Needs: the rust target wasm32-wasip2 (`rustup target add wasm32-wasip2`).
set -euo pipefail
cd "$(dirname "$0")/.."

lock=(flock /tmp/dhruva-build.lock)
if [ "${DHRUVA_BUILD_LOCK_HELD:-}" = 1 ]; then
  lock=()
fi
"${lock[@]}" nice -n 10 env CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" \
  cargo build --release --target wasm32-wasip2 --manifest-path plugins/Cargo.toml

out=target/plugins
rm -rf "$out"
mkdir -p "$out"
count=0
for f in plugins/target/wasm32-wasip2/release/*.wasm; do
  name=$(basename "$f" .wasm)
  # Cargo names the file after the library (`range_rings`); the plugin
  # directory uses dashes.
  cp "$f" "$out/${name//_/-}.wasm"
  count=$((count + 1))
done
echo "built $count plugins into $out"
