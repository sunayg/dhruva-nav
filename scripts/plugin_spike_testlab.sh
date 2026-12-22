#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Android plugin-host spike (plan Task 1): run the instrumentation test on
# Firebase Test Lab and pull the result files. Style of tablet_perf.sh.
#
#   scripts/plugin_spike_testlab.sh <artifact folder> [TARGET ...]
#
# <artifact folder> is the downloaded CI artifact "android-spike" (it holds
# app-profile.apk and app-androidTest.apk). A TARGET is an API number (on the
# virtual device MediumPhone.arm) or MODEL:API, for example
#   scripts/plugin_spike_testlab.sh /tmp/android-spike 26 36
#   scripts/plugin_spike_testlab.sh /tmp/android-spike MediumPhone.arm:28 SH-01L:28 a10:29
# With no TARGET it runs MediumPhone.arm at 26 and 36. Read-only gcloud calls
# confirm the version ids first. Results land in
# build/plugin_spike/<model>-api<N>/ as spike_check_<n>.json.
#
# Firebase Test Lab shuts down on 2027-09-30: run this before then.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
art="${1:-}"
[ -n "$art" ] && [ -f "$art/app-profile.apk" ] && [ -f "$art/app-androidTest.apk" ] || {
  sed -n 4,16p "$0"
  exit 2
}
shift || true
default_model=MediumPhone.arm
pkg=org.dhruvanav.dhruva
out="$root/build/plugin_spike"

run_one() {
  local model="$1" api="$2"
  local supported
  supported="$(gcloud firebase test android models describe "$model" \
    --format='value(supportedVersionIds)' 2>/dev/null || true)"
  echo "$model supports: $supported"
  case ";$supported;" in
    *";$api;"*) ;;
    *) echo "API $api is not listed for $model: skipped" >&2; return 0 ;;
  esac
  local dir="$out/$model-api$api"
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
    --results-dir "plugin-spike-$model-api$api-$(date +%Y%m%d-%H%M%S)" \
    2>&1 | tee "$log" || true   # a failed check still has results to fetch
  fetch "$model" "$api" "$log" || true
}

fetch() {
  local dir="$out/$1-api$2" log="$3"
  local url
  url="$(grep -o 'https://console.developers.google.com/storage/browser/[^] ]*' "$log" | head -1 || true)"
  [ -n "$url" ] || { echo "No results bucket in $log" >&2; return 1; }
  local gs="gs://${url#https://console.developers.google.com/storage/browser/}"
  gs="${gs%/}"
  gcloud storage cp -r "$gs/*" "$dir/" 2>&1 | tail -3
  echo "== $1 API $2 results"
  local f
  for f in $(find "$dir" -name 'spike_check_*.json' | sort -V); do
    python3 - "$f" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
print(f"check {d.get('check')}: {d.get('result')}  engine={d.get('engine')}  {d.get('name')}")
for x in d.get('failures', []) + d.get('not_measurable', []):
    print('   -', x)
PY
  done
  find "$dir" -name 'spike_check_*.json' | grep -q . ||
    { echo "No spike_check_*.json pulled; DHRUVA_SPIKE lines in logcat:"; grep -rh DHRUVA_SPIKE "$dir" | head -120 || true; }
}

targets=("$@")
[ ${#targets[@]} -gt 0 ] || targets=(26 36)
for t in "${targets[@]}"; do
  case "$t" in
    *:*) run_one "${t%%:*}" "${t##*:}" ;;
    *) run_one "$default_model" "$t" ;;
  esac
done
echo "Files are in $out"
