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
# <id>-<version>.dhruvaplugin in the current folder.
#
# With -k, plugin.toml is signed with minisign (https://jedisct1.github.io/minisign/)
# and the package gets plugin.toml.minisig and plugin.toml.pub. PUBLIC_KEY
# defaults to SECRET_KEY with its extension changed to .pub (the file
# `minisign -G` writes).
set -euo pipefail

usage() { sed -n '4,16p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }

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
grep -q '^\[files\]' "$dir/plugin.toml" && { echo "plugin.toml must not have a [files] table; the script adds it" >&2; exit 1; }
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
