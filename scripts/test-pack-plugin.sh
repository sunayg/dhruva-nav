#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tests the manifest check of scripts/pack-plugin.sh: a top-level key or table
# that Dhruva does not know is refused by name before anything is packed, and
# text inside a string or an array is never read as a key. Needs zip and
# sha256sum. The wasm is a stand-in: the packer does not read it.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fails=0
n=0

# try "manifest text": packs it in a new folder; sets $d, $out and $code.
try() {
  n=$((n + 1)); d="$tmp/case$n"
  mkdir -p "$d/src"
  printf '%s\n' "$1" >"$d/src/plugin.toml"
  : >"$d/src/plugin.wasm"
  out=$("$root/scripts/pack-plugin.sh" "$d/src" -o "$d/p.dhruvaplugin" 2>&1)
  code=$?
}

wrong() {
  echo "WRONG $1"
  sed 's/^/        /' <<<"$out" | head -8
  fails=$((fails + 1))
}

packs() { # packs "what" "manifest text"
  try "$2"
  if [ "$code" -eq 0 ] && [ -f "$d/p.dhruvaplugin" ]; then echo "ok    packs: $1"; else wrong "should pack: $1"; fi
}

refuses() { # refuses "what" "words the message must hold" "manifest text"
  try "$3"
  if [ "$code" -ne 0 ] && grep -qF -- "$2" <<<"$out" && [ "$(ls -A "$d")" = src ]; then
    echo "ok    refuses: $1"
  else
    wrong "should refuse, naming $2: $1"
  fi
}

base='id = "org.example.a"
name = "A"
version = "1.0.0"
api = "0.2.0"
author = "A. Author"
licence = "MIT"
source = "https://example.org/p"'

packs "the fixed keys" "$base"
packs "every known key and table, comments and blank lines" "# unknown = 1
$base
description = \"later = 1\"   # later = 2

  memory_mib = 64
storage_mib = 8 # [appearance]

[permissions] # [other]
network = \"Gets data\"

  [network]
hosts = [
  \"a.example.org\", # ] later = 1
  # later = 2
  \"b.example.org\",
]"
packs "an icon name" "$base
icon = \"wind\""
packs "keys inside tables are not top-level keys" "$base
[permissions]
position = \"x\""
packs "quoted and dotted known keys" "$base
\"memory_mib\" = 64
'storage_mib' = 8
permissions.network = \"x\"
network . hosts = [\"a.example.org\"]"
packs "a multi-line string" "$base
description = \"\"\"
later = 1
[appearance]
a \\\"\"\" quote, and # no comment
  [files]
\"\"\"
memory_mib = 64"
packs "a multi-line literal string that ends in a quote" "$base
description = '''
later = 1
[appearance] \\'''' # done
memory_mib = 64"
refuses "an unknown key" "later" "$base
later = \"i.svg\""
refuses "a misspelt limit" "memory_mb" "$base
memory_mb = 64"
refuses "an indented unknown key" "later" "$base
    later = 1"
refuses "a quoted unknown key" "my later" "$base
\"my later\" = 1"
refuses "a dotted unknown key" "appearance" "$base
appearance.colour = \"red\""
refuses "an unknown table" "appearance" "$base
[appearance]
colour = \"red\""
refuses "an unknown table after a known one" "extra" "$base
[permissions]
position = \"x\"
[extra.more]"
refuses "an unknown array of tables" "screens" "$base
[[screens]]"
refuses "a key after a multi-line string" "later" "$base
description = \"\"\"
text\"\"\"\"
later = 1"
refuses "a key after a multi-line array" "later" "$base
description = [
  [\"]\", '['],
]
later = 1"
refuses "a key after strings holding brackets" "later" "$base
description = \"[ { \\\" # '\"
later = 1"
refuses "Windows line ends" "later" "$(printf '%s\nlater = 1\n' "$base" | sed 's/$/\r/')"
refuses "a [files] table" "[files]" "$base
  [files]"

for m in "$root"/plugins/*/plugin.toml; do
  packs "${m#"$root"/}" "$(cat "$m")"
done

if [ "$fails" -ne 0 ]; then echo "$fails wrong"; exit 1; fi
echo "all pack-plugin tests ok"
