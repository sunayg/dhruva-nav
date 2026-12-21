#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks that the permissive plugin crates (Apache-2.0 OR MIT) depend on no
# GPL, LGPL or AGPL crate, and on no other Dhruva crate.
#  1. `cargo deny check licenses` (policy in deny.toml) on the graphs of
#     dhruva-plugin-host and dhruva-plugin-protocol: normal and build
#     dependencies only, only listed licences pass.
#  2. No other dhruva-* crate is reached (cargo metadata + jq).
# Needs: cargo, cargo-deny (`cargo install --locked cargo-deny`), jq.
set -euo pipefail
cd "$(dirname "$0")/.."

roots=(dhruva-plugin-host dhruva-plugin-protocol)
allowed_dhruva=(dhruva-plugin-api dhruva-plugin-sdk dhruva-plugin-protocol dhruva-plugin-host)

meta=$(cargo metadata --format-version 1)
for r in "${roots[@]}"; do
  if ! jq -e --arg r "$r" 'any(.packages[]; .name == $r and .source == null)' \
    <<<"$meta" >/dev/null; then
    echo "crate $r not found" >&2
    exit 1
  fi
done

status=0
for r in "${roots[@]}"; do
  echo "== cargo deny check licenses: $r"
  cargo deny --manifest-path "crates/$r/Cargo.toml" --config deny.toml check licenses || status=1
done

echo "== other dhruva-* crates"
allowed_json=$(printf '%s\n' "${allowed_dhruva[@]}" | jq -R . | jq -s .)
roots_json=$(printf '%s\n' "${roots[@]}" | jq -R . | jq -s .)
others=$(jq -r --argjson roots "$roots_json" --argjson allowed "$allowed_json" '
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
' <<<"$meta")
if [ -n "$others" ]; then
  echo "FAIL: reaches Dhruva crates that are not one of the four permissive ones:" >&2
  echo "$others" >&2
  status=1
else
  echo "none"
fi

[ "$status" -eq 0 ] && echo "OK: no GPL, LGPL or AGPL crate, no other Dhruva crate."
exit "$status"
