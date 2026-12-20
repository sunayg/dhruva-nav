#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Tablet performance check (plan vector-charts-s57, Task 14 step 3) on a
# real budget tablet in Firebase Test Lab, without owning one.
#
#   scripts/tablet_perf.sh build            # stage ENC cells, build APKs
#   scripts/tablet_perf.sh run [MODEL]      # run on a device (default gta8wifi)
#   scripts/tablet_perf.sh all [MODEL]
#
# Needs: flutter, cargo-ndk, the Android SDK, gcloud logged in with a
# project that has the Test Lab API on (gcloud config set project ...).
# ENC_DIR (default ~/Documents/Charts/ENC-test) holds the NOAA cells. They
# are copied into the PROFILE APK's assets only (git-ignored) and are never
# committed. Results land in build/tablet_perf/<model>/.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/app"
enc_dir="${ENC_DIR:-$HOME/Documents/Charts/ENC-test}"
assets="$app/android/app/src/profile/assets/flutter_assets/enc-test"
out="$root/build/tablet_perf"
pkg=org.dhruvanav.dhruva
target="$app/integration_test/chart_perf_test.dart"

build() {
  [ -d "$enc_dir" ] || { echo "No ENC folder at $enc_dir (set ENC_DIR)" >&2; exit 1; }
  rm -rf "$assets"
  mkdir -p "$assets"
  # Cells and updates only; keep the folder layout.
  (cd "$enc_dir" && find . -type f \( -name '*.0[0-9][0-9]' -o -name 'CATALOG.031' \) -print) \
    | sed 's|^\./||' | sort > "$assets/MANIFEST.txt"
  while IFS= read -r rel; do
    mkdir -p "$assets/$(dirname "$rel")"
    cp "$enc_dir/$rel" "$assets/$rel"
  done < "$assets/MANIFEST.txt"
  echo "Staged $(wc -l < "$assets/MANIFEST.txt") ENC files into the profile APK assets"

  cd "$app"
  # Profile mode: frame times from debug mode mean nothing. arm64 only, as
  # the tablets are (the Rust engine is still built for every ABI by gradle).
  flutter build apk --profile --target-platform android-arm64 --target="$target"
  # The instrumentation (test) APK that starts the app and its Dart tests.
  (cd android && ./gradlew app:assembleAndroidTest -Ptarget="$target")
  mkdir -p "$out"
  cp build/app/outputs/flutter-apk/app-profile.apk "$out/app-profile.apk"
  cp build/app/outputs/apk/androidTest/debug/app-debug-androidTest.apk "$out/app-androidTest.apk"
  echo "APKs in $out"
}

run() {
  local model="${1:-gta8wifi}"
  local version
  version="$(gcloud firebase test android models describe "$model" \
    --format='value(supportedVersionIds[-1])' 2>/dev/null)"
  local dir="$out/$model"
  mkdir -p "$dir"
  local log="$dir/gcloud.log"
  # Landscape, like a tablet on a chart table. The test writes
  # dhruva_perf.json into its external files dir; Test Lab copies it out.
  gcloud firebase test android run \
    --type instrumentation \
    --app "$out/app-profile.apk" \
    --test "$out/app-androidTest.apk" \
    --device "model=$model,version=$version,locale=en,orientation=landscape" \
    --timeout 5m \
    --directories-to-pull "/sdcard/Android/data/$pkg/files" \
    --results-dir "dhruva-perf-$(date +%Y%m%d-%H%M%S)" \
    2>&1 | tee "$log" || true   # a failed test still has logs to fetch
  fetch "$model" "$log"
}

# Copy the result files out of the results bucket, and print the numbers.
fetch() {
  local model="$1" log="$2" dir="$out/$1"
  local url
  url="$(grep -o 'https://console.developers.google.com/storage/browser/[^] ]*' "$log" | head -1 || true)"
  [ -n "$url" ] || { echo "No results bucket in $log" >&2; return 1; }
  local gs="gs://${url#https://console.developers.google.com/storage/browser/}"
  gs="${gs%/}"
  gcloud storage cp -r "$gs/*" "$dir/" 2>&1 | tail -3
  local json
  json="$(find "$dir" -name dhruva_perf.json | head -1)"
  if [ -n "$json" ]; then echo "Results: $json"; cat "$json"
  else echo "No dhruva_perf.json pulled; DHRUVA_PERF lines in logcat:"; grep -rh DHRUVA_PERF "$dir" | head -80 || true; fi
}

case "${1:-}" in
  build) build ;;
  run) run "${2:-}" ;;
  all) build; run "${2:-}" ;;
  *) sed -n 4,16p "$0"; exit 2 ;;
esac
