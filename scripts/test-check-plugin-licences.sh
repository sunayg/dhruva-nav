#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests the licence policy in deny.toml: for each licence string, makes a tiny
# crate with that `license`, runs `cargo deny check licenses` on it, and
# checks that it passes or fails as expected. For failures it also records
# whether cargo-deny called the string unparseable or denied it.
#
# Expected: pass, fail, or either (the tool may be lenient or strict, but
# if it accepts the string it must have judged it correctly).
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fails=0
n=0
check() { # check pass|fail|either "licence string"
  local want=$1 lic=$2 d out code got kind=""
  n=$((n + 1)); d="$tmp/case$n"
  mkdir -p "$d/src"
  : >"$d/src/lib.rs"
  printf '[package]\nname = "case%s"\nversion = "0.1.0"\nedition = "2021"\nlicense = "%s"\n' "$n" "$lic" >"$d/Cargo.toml"
  out=$(cd "$d" && cargo deny --manifest-path "$d/Cargo.toml" --config "$root/deny.toml" \
    check licenses 2>&1)
  code=$?
  case $code in
    0) got=pass ;;
    4) got=fail # cargo-deny exit 4: the licenses check failed
       if grep -qE 'parse-error|empty-license-field' <<<"$out"; then kind="parse error"; else kind="denied"; fi ;;
    *) got="harness-error(exit $code)" ;;
  esac
  if [ "$got" = "$want" ] || { [ "$want" = either ] && { [ "$got" = pass ] || [ "$got" = fail ]; }; }; then
    echo "ok    want $want, got $got${kind:+ ($kind)}  [$lic]"
  else
    echo "WRONG want $want, got $got${kind:+ ($kind)}  [$lic]"
    sed 's/^/        /' <<<"$out" | head -8
    fails=$((fails + 1))
  fi
}

check either 'MIT or GPL-3.0'
check fail 'MIT GPL-3.0'
check fail 'MIT OR (GPL-3.0'
check fail ''
check fail 'gpl-3.0'
check fail 'GPL-2.0-or-later WITH Classpath-exception-2.0'
check fail '(Apache-2.0 OR GPL-3.0) AND LGPL-2.1'
check fail 'GPL-3.0-only'
check fail 'AGPL-3.0-or-later'

check pass 'MIT OR Apache-2.0'
check pass 'Apache-2.0 WITH LLVM-exception'
check pass '(MIT OR GPL-2.0-or-later) AND Apache-2.0'
check pass 'MIT/Apache-2.0'
check either 'mit or apache-2.0'
check pass 'MPL-2.0'

if [ "$fails" -ne 0 ]; then echo "$fails wrong"; exit 1; fi
echo "all licence policy tests ok"
