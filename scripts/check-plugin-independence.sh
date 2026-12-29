#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The app names no plugin (design §0, rule 1): it has no code, words or tests
# that need a particular one. This stops them coming back.
#
# Allowed, because neither needs a plugin:
#  - a comment that gives an example, marked "for example" or "e.g." on the
#    same line;
#  - "Routing" in dhruva-s52: the S-52 standard's own name for a chart
#    drawing priority.
set -euo pipefail
cd "$(dirname "$0")/.."

# Generated code and build output are not ours to word.
skip=(--exclude-dir=target --exclude-dir=.dart_tool
  --exclude-dir=build --exclude='frb_generated*')
example='^[^:]*:[0-9]+:[[:space:]]*//.*(for example|e\.g\.)'
s52='^crates/dhruva-s52/src/library\.rs:[0-9]+:[[:space:]]*"Routing" => '
failed=0

check() { # words, then the folders to look in
  local words=$1
  shift
  local found
  found=$(grep -rniE "${skip[@]}" "$words" "$@" |
    grep -v '^app/lib/src/rust/' | grep -vE "$example" | grep -vE "$s52" || true)
  if [ -n "$found" ]; then
    printf '%s\n' "$found"
    failed=1
  fi
}

check 'org\.dhruva\.(weather|routing)|weather|forecast|routing' \
  app/lib app/rust/src crates/*/src crates/dhruva-plugin-api/wit
check 'org\.dhruva\.(weather|routing)' app/test app/integration_test crates/*/tests

if [ "$failed" != 0 ]; then
  echo "A plugin is named above. The app must work with any plugin, or none." >&2
  exit 1
fi
