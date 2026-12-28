#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Makes .frb_web_int/: a copy of flutter_rust_bridge in which a Rust i64 is
# a Dart int on the web too (upstream makes it BigInt there). The app's
# Dart code treats i64 fields as int, so without this it does not compile
# for the web. Safe only because the Rust engine never runs in these
# prototypes: everything goes through the fake engine.
set -eu
cd "$(dirname "$0")/.."
# The version the app pins. Re-check this patch when it changes (README).
ver="$(sed -n 's/^  flutter_rust_bridge: *\([0-9.]*\)$/\1/p' ../../app/pubspec.yaml)"
[ -n "$ver" ] || { echo "no flutter_rust_bridge version in app/pubspec.yaml" >&2; exit 1; }
src="${PUB_CACHE:-$HOME/.pub-cache}/hosted/pub.dev/flutter_rust_bridge-$ver"
[ -d "$src" ] || (cd ../../app && flutter pub get)
rm -rf .frb_web_int
cp -r "$src" .frb_web_int
chmod -R u+w .frb_web_int
f=.frb_web_int/lib/src/platform_types/_web.dart
sed -i \
  -e 's/^typedef PlatformInt64 = BigInt;/typedef PlatformInt64 = int;/' \
  -e 's/BigInt.from(ptrToInt(ptr))/ptrToInt(ptr)/' \
  -e 's/=> PlatformInt64.from(value);/=> value;/' "$f"
# The rest of the bridge's web side, to match: i64 read and written as int,
# and Int64List backed by dart:typed_data as on Linux and Android.
python3 - <<'PY'
import re
base = ".frb_web_int/lib/src/"
def patch(path, pairs):
    p = base + path
    s = open(p).read()
    for a, b in pairs:
        assert a in s, (path, a)
        s = s.replace(a, b)
    open(p, "w").write(s)
patch("third_party/flutter_foundation_serialization/_web.dart", [
    ("getBigInt64(endian: endian);", "getBigInt64(endian: endian).toInt();"),
    ("putBigInt64(value, endian: endian);",
     "putBigInt64(BigInt.from(value), endian: endian);"),
])
patch("manual_impl/_web.dart", [
    ("BigInt dcoDecodeI64(Object? raw) => jsBigIntToDartBigInt(raw);",
     "int dcoDecodeI64(Object? raw) => jsBigIntToDartBigInt(raw).toInt();"),
    ("Int64List.raw(_toListBigInt(raw));",
     "Int64List.fromList([for (final b in _toListBigInt(raw)) b.toInt()]);"),
])
io = open(base + "generalized_typed_data/_io.dart").read()
cls = re.search(r"/// A strict version of \[\$data\.Int64List\].*?\n}\n", io, re.S).group(0)
web = base + "generalized_typed_data/_web.dart"
s = open(web).read()
s = re.sub(r"/// A list whose elements are Int64\nclass Int64List .*?\n}\n", lambda m: cls, s, flags=re.S)
s = s.replace("import 'dart:typed_data' hide Int64List, Uint64List;",
              "import 'dart:typed_data' hide Int64List, Uint64List;\nimport 'dart:typed_data' as $data;")
open(web, "w").write(s)
PY
grep -n "PlatformInt64 = int" "$f"
