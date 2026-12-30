#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Check an Android App Bundle before it goes to Google Play.
#
#   scripts/check_aab.sh <bundle.aab> <version code> <signed.apk> \
#       <bundletool.jar>
#
# Fails, with a plain message, unless
# - the bundle holds the 64-bit CPU types arm64-v8a and x86_64, each with
#   the Rust engine, the plugin host and Flutter, and no other (no 32-bit
#   ARM);
# - its version code is the one given;
# - it is signed, by the same key as the APK (which the APK check already
#   holds to the release key, never the debug key);
# - its native libraries are stripped, and it carries the Rust engine's
#   debug symbols (with line tables) for both CPU types in its metadata,
#   where Google Play reads them.
# apksigner prints "Signer #1 certificate SHA-256 digest:" or, in newer
# versions, "V2 Signer: certificate SHA-256 digest:"; both are read.
# Needs unzip, readelf, keytool, jarsigner, java and apksigner (from
# $ANDROID_HOME/build-tools, or on the PATH).
set -euo pipefail

if [ $# -ne 4 ]; then
  sed -n '4,7p' "$0" >&2
  exit 2
fi
aab=$1
want_code=$2
apk=$3
bundletool=$4
meta=BUNDLE-METADATA/com.android.tools.build.debugsymbols
abis=(arm64-v8a x86_64)
libs=(libdhruva_bridge.so libdhruva_plugin_host.so libflutter.so libapp.so)

fail() {
  echo "::error::$*" >&2
  exit 1
}

tmp="${RUNNER_TEMP:-$HOME/.cache/dhruva-scratch}"
mkdir -p "$tmp"
work=$(mktemp -d "$tmp/check-aab.XXXXXX")
trap 'rm -rf "$work"' EXIT

# Listings are read once: grep -q in a pipe would cut the writer short.
aab_files=$(unzip -Z1 "$aab") || fail "Cannot read $aab."

# 1. CPU types.
found=$(sed -n 's|^base/lib/\([^/]*\)/.*|\1|p' <<<"$aab_files" | sort -u | tr '\n' ' ')
want="$(printf '%s\n' "${abis[@]}" | sort | tr '\n' ' ')"
if [ "$found" != "$want" ]; then
  grep '^base/lib/' <<<"$aab_files" >&2
  fail "Bundle CPU types are '${found% }', want '${want% }'."
fi
for abi in "${abis[@]}"; do
  for lib in "${libs[@]}"; do
    grep -qx "base/lib/$abi/$lib" <<<"$aab_files" ||
      fail "Bundle has no base/lib/$abi/$lib."
  done
done
echo "CPU types: ${found% }"

# 2. Stripped libraries: the debug info goes to the symbols zip, not users.
unzip -q "$aab" 'base/lib/*' -d "$work/aab"
for so in "$work"/aab/base/lib/*/*.so; do
  sections=$(readelf -S "$so" 2>&1) || fail "${so#"$work/aab/"} is not a library: $sections"
  if grep -q '\.debug_info' <<<"$sections"; then
    fail "${so#"$work/aab/"} still has debug info: it was not stripped."
  fi
done
echo "Libraries are stripped."

# 3. Debug symbols for the Rust engine, for both CPU types.
for abi in "${abis[@]}"; do
  dbg="$meta/$abi/libdhruva_bridge.so.dbg"
  if ! grep -qx "$dbg" <<<"$aab_files"; then
    grep '^BUNDLE-METADATA/' <<<"$aab_files" >&2 || true
    fail "Bundle has no $dbg."
  fi
  unzip -q -o "$aab" "$dbg" -d "$work/sym"
  sections=$(readelf -S "$work/sym/$dbg" 2>&1) ||
    fail "$dbg is not a library: $sections"
  grep -q '\.debug_line' <<<"$sections" ||
    fail "$dbg has no line tables."
done
echo "Debug symbols: Rust engine for ${abis[*]}."

# 4. Version code.
code=$(java -jar "$bundletool" dump manifest --bundle "$aab" \
  --xpath /manifest/@android:versionCode)
[ "$code" = "$want_code" ] || fail "Bundle version code is '$code', want '$want_code'."
echo "Version code: $code"

# 5. Signed by the APK's key.
verify=$(jarsigner -verify "$aab" 2>&1) || fail "Bundle signature does not verify: $verify"
grep -q '^jar verified' <<<"$verify" || fail "Bundle signature does not verify."
aab_cert=$(keytool -printcert -jarfile "$aab" |
  sed -n 's/^[[:space:]]*SHA256: *//p' | sed -n 1p | tr -d ':' | tr 'A-F' 'a-f')
[ -n "$aab_cert" ] || fail "Bundle is not signed."
apksigner=$(command -v apksigner ||
  ls "${ANDROID_HOME:-/nonexistent}"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1)
[ -n "$apksigner" ] || fail "apksigner not found."
apk_cert=$("$apksigner" verify --print-certs "$apk" |
  sed -n 's/^.*[Ss]igner.* certificate SHA-256 digest: *//p' | sed -n 1p |
  tr -d ':' | tr 'A-F' 'a-f')
[ -n "$apk_cert" ] || fail "Could not read the APK's signer."
[ "$aab_cert" = "$apk_cert" ] ||
  fail "Bundle is signed by a different key than the APK ($aab_cert, APK $apk_cert)."
echo "Signed by the APK's key: SHA-256 $aab_cert"
echo "Bundle checks passed."
