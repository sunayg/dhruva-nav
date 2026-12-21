#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks that the permissive plugin crates (Apache-2.0 OR MIT) depend on no
# GPL, LGPL or AGPL crate, and on no other Dhruva crate. It walks the normal
# and build dependencies of dhruva-plugin-host and dhruva-plugin-protocol.
# Needs: cargo, jq, awk.
set -euo pipefail
cd "$(dirname "$0")/.."

roots=(dhruva-plugin-host dhruva-plugin-protocol)
allowed_dhruva=" dhruva-plugin-api dhruva-plugin-sdk dhruva-plugin-protocol dhruva-plugin-host "

meta=$(cargo metadata --format-version 1)

status=0
roots_json=$(printf '%s\n' "${roots[@]}" | jq -R . | jq -s .)

for r in "${roots[@]}"; do
  if ! jq -e --arg r "$r" 'any(.packages[]; .name == $r and .source == null)' \
    <<<"$meta" >/dev/null; then
    echo "crate $r not found" >&2
    exit 1
  fi
done

# One line per crate reached: name <TAB> version <TAB> licence.
crates=$(jq -r --argjson roots "$roots_json" '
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
  | $ids[] | $pk[.] | [.name, .version, (.license // "NONE")] | @tsv
' <<<"$meta")

count=$(wc -l <<<"$crates")
echo "Checked $count crates reached from: ${roots[*]}"

# Evaluate each SPDX expression. "A OR B" passes if either side passes,
# "A AND B" needs both, "X WITH Y" is judged by X. A missing licence fails.
failures=$(awk -F'\t' -v allowed="$allowed_dhruva" '
  function bad(id) { return id ~ /^(A|L)?GPL(-|$)/ }
  function peek() { return tok[pos] }
  function parse_or(   v, w) {
    v = parse_and()
    while (peek() == "OR") { pos++; w = parse_and(); v = (v || w) }
    return v
  }
  function parse_and(   v, w) {
    v = parse_atom()
    while (peek() == "AND") { pos++; w = parse_atom(); v = (v && w) }
    return v
  }
  function parse_atom(   v, id) {
    if (peek() == "(") { pos++; v = parse_or(); if (peek() == ")") pos++; return v }
    id = tok[pos++]
    if (peek() == "WITH") { pos += 2 }
    return !bad(id)
  }
  {
    name = $1; ver = $2; lic = $3
    if (name ~ /^dhruva-/ && index(allowed, " " name " ") == 0) {
      printf "%s %s: Dhruva crate that is not one of the four permissive ones (licence %s)\n", name, ver, lic
      next
    }
    if (lic == "NONE") { printf "%s %s: no licence expression\n", name, ver; next }
    e = lic
    gsub(/\//, " OR ", e)
    gsub(/\(/, " ( ", e); gsub(/\)/, " ) ", e)
    n = split(e, tok, /[ \t]+/)
    # drop empty fields from split
    m = 0; delete t2
    for (i = 1; i <= n; i++) if (tok[i] != "") t2[++m] = tok[i]
    delete tok; for (i = 1; i <= m; i++) tok[i] = t2[i]
    tok[m + 1] = ""; pos = 1
    if (!parse_or()) printf "%s %s: licence \"%s\" needs a GPL, LGPL or AGPL licence\n", name, ver, lic
  }
' <<<"$crates")

if [ -n "$failures" ]; then
  echo "FAIL:" >&2
  echo "$failures" >&2
  exit 1
fi

# Licences seen, for the record.
echo "Licences in the tree:"
cut -f3 <<<"$crates" | sort | uniq -c | sort -rn
echo "OK: no GPL, LGPL or AGPL crate, no other Dhruva crate."
exit $status
