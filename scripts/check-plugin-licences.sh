#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks that the permissive plugin crates (Apache-2.0 OR MIT) depend on no
# GPL, LGPL or AGPL crate, and on no other Dhruva crate.
#  1. `cargo deny check licenses` (policy in deny.toml) on the graphs of
#     dhruva-plugin-host and dhruva-plugin-protocol (members of the root
#     workspace) and of dhruva-plugin-testkit and dhruva-plugin-sdk (each its
#     own build, outside the root workspace; the kit with the host's
#     `testkit` feature): normal and build dependencies only, only listed
#     licences pass.
#  2. No other dhruva-* crate is reached (cargo metadata + jq).
# Needs: cargo, cargo-deny (`cargo install --locked cargo-deny`), jq.
set -euo pipefail
cd "$(dirname "$0")/.."

roots=(dhruva-plugin-host dhruva-plugin-protocol)
# Not in the root workspace: checked on their own manifests.
standalone=(dhruva-plugin-testkit dhruva-plugin-sdk)
allowed_dhruva=(dhruva-plugin-api dhruva-plugin-sdk dhruva-plugin-protocol dhruva-plugin-host dhruva-plugin-testkit)

meta=$(cargo metadata --format-version 1)
for r in "${roots[@]}"; do
  if ! jq -e --arg r "$r" 'any(.packages[]; .name == $r and .source == null)' \
    <<<"$meta" >/dev/null; then
    echo "crate $r not found" >&2
    exit 1
  fi
done

declare -A smeta
for r in "${standalone[@]}"; do
  smeta[$r]=$(cargo metadata --format-version 1 --manifest-path "crates/$r/Cargo.toml")
  if ! jq -e --arg r "$r" 'any(.packages[]; .name == $r and .source == null)' \
    <<<"${smeta[$r]}" >/dev/null; then
    echo "crate $r not found" >&2
    exit 1
  fi
done

status=0
# The kit's own lock file must name the same Wasmtime as the root one.
wt() { awk '/^name = "wasmtime"$/ {getline; print; exit}' "$1"; }
if [ "$(wt Cargo.lock)" != "$(wt crates/dhruva-plugin-testkit/Cargo.lock)" ]; then
  echo "FAIL: Wasmtime differs: root $(wt Cargo.lock), testkit $(wt crates/dhruva-plugin-testkit/Cargo.lock)" >&2
  status=1
fi
for r in "${roots[@]}" "${standalone[@]}"; do
  echo "== cargo deny check licenses: $r"
  cargo deny --manifest-path "crates/$r/Cargo.toml" --config deny.toml check licenses || status=1
done

echo "== other dhruva-* crates"
allowed_json=$(printf '%s\n' "${allowed_dhruva[@]}" | jq -R . | jq -s .)
# Dhruva crates reached from the given roots, other than the allowed ones.
# Usage: others_of <metadata> <roots json>
others_of() {
  jq -r --argjson roots "$2" --argjson allowed "$allowed_json" '
  (.resolve.nodes | map({key: .id, value: .deps}) | from_entries) as $deps
  | (.packages | map({key: .id, value: .}) | from_entries) as $pk
  | [.packages[] | select(.source == null and (.name | IN($roots[]))) | .id] as $start
  | ({seen: {}, todo: $start}
     | until(.todo | length == 0;
         .todo[0] as $n
         | .todo |= .[1:]
         | if .seen[$n] then .
           else .seen[$n] = true
             | .todo += [$deps[$n][]?
                 | select(any(.dep_kinds[]; .kind != "dev"))
                 | .pkg]
           end)
     | .seen | keys) as $ids
  | $ids[] | $pk[.].name | select(startswith("dhruva-") and (IN($allowed[]) | not))
' <<<"$1"
}
roots_json=$(printf '%s\n' "${roots[@]}" | jq -R . | jq -s .)
others=$(others_of "$meta" "$roots_json")
for r in "${standalone[@]}"; do
  more=$(others_of "${smeta[$r]}" "$(printf '%s\n' "$r" | jq -R . | jq -s .)")
  others=$(printf '%s\n%s' "$others" "$more")
done
others=$(sed '/^$/d' <<<"$others")
if [ -n "$others" ]; then
  echo "FAIL: reaches Dhruva crates that are not one of the permissive ones:" >&2
  echo "$others" >&2
  status=1
else
  echo "none"
fi

[ "$status" -eq 0 ] && echo "OK: no GPL, LGPL or AGPL crate, no other Dhruva crate."
exit "$status"
