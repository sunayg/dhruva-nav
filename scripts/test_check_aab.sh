#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests for check_aab.sh's CPU-type check with small fake bundles. The
# other checks need a real bundle; CI runs them on every release build.
# Run: scripts/test_check_aab.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$HOME/.cache/dhruva-scratch"
work=$(mktemp -d "$HOME/.cache/dhruva-scratch/test-check-aab.XXXXXX")
trap 'rm -rf "$work"' EXIT
fails=0

fake_aab() { # name abi...
  local name=$1 dir="$work/$1"
  shift
  mkdir -p "$dir"
  for abi in "$@"; do
    mkdir -p "$dir/base/lib/$abi"
    for lib in libdhruva_bridge.so libdhruva_plugin_host.so libflutter.so libapp.so; do
      echo fake > "$dir/base/lib/$abi/$lib"
    done
  done
  (cd "$dir" && zip -qr "$work/$name.aab" base)
}

refused_with() { # name message
  local out
  if out=$("$here/check_aab.sh" "$work/$1.aab" 1 none none 2>&1); then
    echo "FAIL: $1 passed"
    fails=$((fails + 1))
  elif ! grep -q "$2" <<<"$out"; then
    echo "FAIL: $1: want '$2', got: $out"
    fails=$((fails + 1))
  fi
}

fake_aab arm32 arm64-v8a armeabi-v7a x86_64
refused_with arm32 "CPU types are 'arm64-v8a armeabi-v7a x86_64'"
fake_aab no_x64 arm64-v8a
refused_with no_x64 "CPU types are 'arm64-v8a'"
fake_aab good arm64-v8a x86_64
rm "$work/good/base/lib/x86_64/libdhruva_bridge.so"
(cd "$work/good" && rm "$work/good.aab" && zip -qr "$work/good.aab" base)
refused_with good "no base/lib/x86_64/libdhruva_bridge.so"
# A bundle without the plugin host would run without plugins and say nothing.
fake_aab no_host arm64-v8a x86_64
rm "$work/no_host/base/lib/arm64-v8a/libdhruva_plugin_host.so"
(cd "$work/no_host" && rm "$work/no_host.aab" && zip -qr "$work/no_host.aab" base)
refused_with no_host "no base/lib/arm64-v8a/libdhruva_plugin_host.so"
fake_aab abis_ok arm64-v8a x86_64
# Past the CPU types, the fake libraries are not ELF files.
refused_with abis_ok "libapp.so is not a library"

# A library that still carries debug info is refused.
if command -v gcc >/dev/null; then
  fake_aab debug arm64-v8a x86_64
  echo 'int f(void) { return 1; }' > "$work/f.c"
  gcc -g -shared -fPIC -o "$work/debug/base/lib/x86_64/libapp.so" "$work/f.c"
  for so in "$work"/debug/base/lib/*/*.so; do
    [ -s "$so" ] && file "$so" | grep -q ELF && continue
    gcc -s -shared -fPIC -o "$so" "$work/f.c"
  done
  (cd "$work/debug" && rm "$work/debug.aab" && zip -qr "$work/debug.aab" base)
  refused_with debug "x86_64/libapp.so still has debug info"
else
  echo "(no gcc: skipped the debug info test)"
fi

if [ "$fails" -ne 0 ]; then
  echo "$fails failed"
  exit 1
fi
echo "check_aab: all tests passed"
