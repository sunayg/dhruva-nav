#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Runs integration_test/plugins_test.dart on Firebase Test Lab: the plugin host
# on a real Android system, storage through the engine, and the anchor alarm
# while the host is killed. Style of tablet_perf.sh.
#
#   scripts/plugins_testlab.sh <artifact folder> MODEL:API ...
#
# <artifact folder> is the downloaded CI artifact "plugins-testlab" (from the
# workflow "Flutter", job android-testlab-apks: it holds app-debug.apk and
# app-androidTest.apk). A target is MODEL:API, for example
#   scripts/plugins_testlab.sh ~/Downloads/plugins-testlab MediumPhone.arm:29 MediumPhone.arm:36
#   scripts/plugins_testlab.sh ~/Downloads/plugins-testlab SH-01L:28 a10:29
# The outcome of each target is printed at the end, and gcloud's own log is
# in build/plugins_testlab/<model>-api<N>/gcloud.log. A model must list the
# API (read-only gcloud calls check it first); if not, the target is skipped.
#
# Firebase Test Lab shuts down on 2027-09-30: run this before then.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
art="${1:-}"
[ -n "$art" ] && [ -f "$art/app-debug.apk" ] && [ -f "$art/app-androidTest.apk" ] || {
  sed -n 4,18p "$0"
  exit 2
}
shift
[ $# -gt 0 ] || { echo "Give at least one MODEL:API" >&2; sed -n 4,18p "$0"; exit 2; }
out="$root/build/plugins_testlab"
summary=()

run_one() {
  local model="$1" api="$2"
  local supported
  supported="$(gcloud firebase test android models describe "$model" \
    --format='value(supportedVersionIds)' 2>/dev/null || true)"
  echo "$model supports: $supported"
  case ";$supported;" in
    *";$api;"*) ;;
    *) echo "API $api is not listed for $model: skipped" >&2
       summary+=("$model API $api: SKIPPED (not listed)"); return 0 ;;
  esac
  local dir="$out/$model-api$api"
  mkdir -p "$dir"
  local log="$dir/gcloud.log" status=0
  gcloud firebase test android run \
    --type instrumentation \
    --app "$art/app-debug.apk" \
    --test "$art/app-androidTest.apk" \
    --device "model=$model,version=$api,locale=en,orientation=portrait" \
    --timeout 30m \
    --results-dir "plugins-testlab-$model-api$api-$(date +%Y%m%d-%H%M%S)" \
    2>&1 | tee "$log" || status=$?
  # gcloud exits non-zero when the test fails; the table in its log says why.
  local outcome
  outcome="$(grep -E -i 'Passed|Failed|Error|Inconclusive|Skipped' "$log" | grep -E '[│|]' | tail -1 || true)"
  if [ "$status" -eq 0 ]; then
    summary+=("$model API $api: PASSED ${outcome:+($outcome)}")
  else
    summary+=("$model API $api: FAILED (gcloud exit $status) ${outcome:+($outcome)}")
  fi
}

for t in "$@"; do
  case "$t" in
    *:*) run_one "${t%%:*}" "${t##*:}" ;;
    *) echo "A target is MODEL:API, not '$t'" >&2; exit 2 ;;
  esac
done
echo
echo "== Outcome"
printf '%s\n' "${summary[@]}"
echo "Logs are in $out"
