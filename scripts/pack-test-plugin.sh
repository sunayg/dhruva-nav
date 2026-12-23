#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds the range-rings sample plugin and packs it as
# app/assets/test-plugins/range-rings.dhruvaplugin, for
# app/integration_test/plugins_test.dart (the package is not in git).
# Needs what scripts/build-plugins.sh and scripts/pack-plugin.sh need
# (the wasm32-wasip2 target, zip, sha256sum). The id is not a reserved one
# (org.dhruva.*, org.dhruvanav.*): those install only when signed by the
# project key, and this package is unsigned. SKIP_BUILD=1 packs the
# target/plugins/range-rings.wasm that is already there.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "${SKIP_BUILD:-}" != 1 ]; then
  scripts/build-plugins.sh
fi
wasm=target/plugins/range-rings.wasm
[ -f "$wasm" ] || { echo "no $wasm: run scripts/build-plugins.sh" >&2; exit 1; }

out=app/assets/test-plugins
mkdir -p "$out"
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp "$wasm" "$dir/plugin.wasm"
cat > "$dir/plugin.toml" <<'TOML'
id = "org.example.range-rings"
name = "Range rings"
version = "0.1.0"
api = "0.1.0"
author = "Dhruva contributors"
licence = "Apache-2.0 OR MIT"
source = "https://github.com/sunayg/dhruva-nav"
description = "Sample plugin: range rings around a saved mark or the boat."

[permissions]
position = "Centre the rings on the boat when no mark is named."
routes_read = "Find the mark you name in the settings."
TOML
scripts/pack-plugin.sh "$dir" -o "$out/range-rings.dhruvaplugin"
ls -l "$out/range-rings.dhruvaplugin"
