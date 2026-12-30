#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0 OR MIT
#
# Build a .dhruvaplugin package from a folder (spec §8.1).
#
#   scripts/pack-plugin.sh DIR [-o OUT] [-k SECRET_KEY [-p PUBLIC_KEY]]
#
# DIR holds plugin.toml and plugin.wasm (and any other files the plugin
# needs). The script adds a [files] table with the sha256 of every file
# but plugin.toml, so DIR/plugin.toml must not have one. OUT defaults to
# <id>-<version>.dhruvaplugin in the current folder. A top-level key or
# table that Dhruva does not know is refused: Dhruva would skip it.
#
# With -k, plugin.toml is signed with minisign (https://jedisct1.github.io/minisign/)
# and the package gets plugin.toml.minisig and plugin.toml.pub. PUBLIC_KEY
# defaults to SECRET_KEY with its extension changed to .pub (the file
# `minisign -G` writes).
set -euo pipefail

usage() { sed -n '4,17p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }

dir="" out="" seckey="" pubkey=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="${2:?-o needs a file name}"; shift 2 ;;
    -k) seckey="${2:?-k needs a secret key file}"; shift 2 ;;
    -p) pubkey="${2:?-p needs a public key file}"; shift 2 ;;
    -h|--help) usage ;;
    -*) echo "unknown option: $1" >&2; usage ;;
    *) [ -z "$dir" ] || usage; dir="$1"; shift ;;
  esac
done
[ -n "$dir" ] || usage
[ -f "$dir/plugin.toml" ] || { echo "no plugin.toml in $dir" >&2; exit 1; }
[ -f "$dir/plugin.wasm" ] || { echo "no plugin.wasm in $dir" >&2; exit 1; }

# The top-level keys and tables of plugin.toml that Dhruva reads ([files] is
# added below). Keep in step with RawManifest in the engine's package.rs.
known="id name version api author licence source description icon memory_mib storage_mib permissions network"

# The first top-level key or table that is not in $known. It follows strings,
# comments and brackets, so that text inside them is not read as a key. It
# does not check that the file is good TOML; Dhruva does.
unknown="$(awk -v known="$known" -v sq="'" '
  # The first part of the key or table name that starts s.
  function first_name(s,   q, end) {
    q = substr(s, 1, 1)
    if (q == "\"" || q == sq) {
      s = substr(s, 2)
      end = index(s, q)
      return end ? substr(s, 1, end - 1) : s
    }
    sub(/[ \t]*[].=#].*$/, "", s)
    return s
  }
  function check(name) {
    if (!(name in ok)) { print name; exit }
  }
  BEGIN { split(known, list, " "); for (i in list) ok[list[i]] = 1 }
  {
    sub(/\r$/, "")
    if (NR == 1) sub(/^\357\273\277/, "")
    # A line starts a key or a table only outside strings and brackets.
    if (mode == "" && depth == 0) {
      s = $0
      sub(/^[ \t]+/, "", s)
      if (substr(s, 1, 1) == "[") {
        sub(/^\[\[?[ \t]*/, "", s)
        check(first_name(s))
        in_table = 1
        next
      }
      if (s != "" && substr(s, 1, 1) != "#" && !in_table) check(first_name(s))
    }
    len = length($0)
    for (i = 1; i <= len; i++) {
      c = substr($0, i, 1)
      three = substr($0, i, 3)
      if (mode == "") {
        if (c == "#") break
        if (three == "\"\"\"" || three == sq sq sq) { mode = three; i += 2 }
        else if (c == "\"" || c == sq) mode = c
        else if (c == "[" || c == "{") depth++
        else if (c == "]" || c == "}") depth--
      } else if (c == "\\" && substr(mode, 1, 1) == "\"") {
        i++
      } else if (length(mode) == 1) {
        if (c == mode) mode = ""
      } else if (three == mode) {
        # Up to two more quotes may end the text of the string.
        i += 2
        while (substr($0, i + 1, 1) == substr(mode, 1, 1)) i++
        mode = ""
      }
    }
    if (length(mode) == 1) mode = ""
  }
' "$dir/plugin.toml")"
case "$unknown" in
  "") ;;
  files) echo "plugin.toml must not have a [files] table; the script adds it" >&2; exit 1 ;;
  *) echo "plugin.toml has a key or table Dhruva does not know: $unknown" >&2; exit 1 ;;
esac

for tool in zip sha256sum; do
  command -v "$tool" >/dev/null || { echo "needs $tool" >&2; exit 1; }
done
if [ -n "$seckey" ]; then
  command -v minisign >/dev/null || { echo "needs minisign to sign" >&2; exit 1; }
  [ -n "$pubkey" ] || pubkey="${seckey%.*}.pub"
  [ -f "$pubkey" ] || { echo "public key $pubkey not found (use -p)" >&2; exit 1; }
fi

field() { sed -n "s/^$1 *= *\"\\(.*\\)\" *\$/\\1/p" "$dir/plugin.toml" | head -n 1; }
id="$(field id)"; version="$(field version)"
[ -n "$id" ] && [ -n "$version" ] || { echo "plugin.toml needs id and version as plain strings" >&2; exit 1; }
[ -n "$out" ] || out="$id-$version.dhruvaplugin"
case "$out" in /*) ;; *) out="$PWD/$out" ;; esac

# Work in a scratch folder next to the output, never in /tmp.
work="$(mktemp -d "$out.work.XXXXXX")"
trap 'rm -rf "$work"' EXIT
cp -R "$dir"/. "$work/"
rm -f "$work/plugin.toml.minisig" "$work/plugin.toml.pub"

{
  printf '\n[files]\n'
  (cd "$work" && find . -type f ! -name plugin.toml -printf '%P\n' | LC_ALL=C sort |
    while IFS= read -r f; do
      printf '"%s" = "%s"\n' "$f" "$(sha256sum "$f" | cut -d' ' -f1)"
    done)
} >> "$work/plugin.toml"

if [ -n "$seckey" ]; then
  minisign -S -s "$seckey" -m "$work/plugin.toml" -x "$work/plugin.toml.minisig"
  cp "$pubkey" "$work/plugin.toml.pub"
fi

rm -f "$out"
# -X: no extra file attributes; -D: no directory entries (the engine refuses them).
(cd "$work" && zip -X -D -q -r "$out" .)
echo "$out"
