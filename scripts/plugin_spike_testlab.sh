#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Android plugin-host spike (plan Task 1): run the instrumentation test on
# Firebase Test Lab and pull the result files. Style of tablet_perf.sh.
#
#   scripts/plugin_spike_testlab.sh <artifact folder> [API ...]
#
# <artifact folder> is the downloaded CI artifact "android-spike" (it holds
# app-profile.apk and app-androidTest.apk). APIs default to "26 36", on the
# virtual device MediumPhone.arm. Read-only gcloud calls confirm the version
# ids first. Results land in build/plugin_spike/<api>/ as spike_check_<n>.json.
#
# Firebase Test Lab shuts down on 2027-09-30: run this before then.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
art="${1:-}"
[ -n "$art" ] && [ -f "$art/app-profile.apk" ] && [ -f "$art/app-androidTest.apk" ] || {
  sed -n 4,13p "$0"
  exit 2
}
shift || true
apis=("$@")
[ ${#apis[@]} -gt 0 ] || apis=(26 36)
model=MediumPhone.arm
pkg=org.dhruvanav.dhruva
out="$root/build/plugin_spike"

supported="$(gcloud firebase test android models describe "$model" \
  --format='value(supportedVersionIds)' 2>/dev/null)"
echo "$model supports: $supported"

run_one() {
  local api="$1"
  case ";$supported;" in
    *"'$api'"*|*"$api;"*|*"$api,"*|*" $api"*) ;;
    *) echo "API $api is not listed for $model" >&2; return 1 ;;
  esac
  local dir="$out/api$api"
  mkdir -p "$dir"
  local log="$dir/gcloud.log"
  # The test writes spike_check_<n>.json into its external files dir; Test
  # Lab copies the folder out. Portrait is fine: nothing here is visual.
  gcloud firebase test android run \
    --type instrumentation \
    --app "$art/app-profile.apk" \
    --test "$art/app-androidTest.apk" \
    --device "model=$model,version=$api,locale=en,orientation=portrait" \
    --timeout 30m \
    --directories-to-pull "/sdcard/Android/data/$pkg/files" \
    --results-dir "plugin-spike-api$api-$(date +%Y%m%d-%H%M%S)" \
    2>&1 | tee "$log" || true   # a failed check still has results to fetch
  fetch "$api" "$log"
}

fetch() {
  local api="$1" log="$2" dir="$out/api$1"
  local url
  url="$(grep -o 'https://console.developers.google.com/storage/browser/[^] ]*' "$log" | head -1 || true)"
  [ -n "$url" ] || { echo "No results bucket in $log" >&2; return 1; }
  local gs="gs://${url#https://console.developers.google.com/storage/browser/}"
  gs="${gs%/}"
  gcloud storage cp -r "$gs/*" "$dir/" 2>&1 | tail -3
  echo "== API $api results"
  local f
  for f in $(find "$dir" -name 'spike_check_*.json' | sort -V); do
    python3 - "$f" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
print(f"check {d.get('check')}: {d.get('result')}  {d.get('name')}")
for x in d.get('failures', []):
    print('   -', x)
PY
  done
  find "$dir" -name 'spike_check_*.json' | grep -q . ||
    { echo "No spike_check_*.json pulled; DHRUVA_SPIKE lines in logcat:"; grep -rh DHRUVA_SPIKE "$dir" | head -120 || true; }
}

for api in "${apis[@]}"; do run_one "$api"; done
echo "Files are in $out"
