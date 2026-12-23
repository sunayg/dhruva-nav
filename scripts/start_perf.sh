#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Start-up time on a phone with a large chart set (issue #89), in Firebase
# Test Lab. See app/integration_test/start_perf_test.dart.
#
#   scripts/start_perf.sh build            # stage charts, build APKs
#   scripts/start_perf.sh run [MODEL]      # run on a device (default a04s)
#   scripts/start_perf.sh all [MODEL]
#
# Needs what scripts/tablet_perf.sh needs. KAP_DIR holds KAP files (the
# 300 smallest are used); ENC_DIR (default ~/Documents/Charts/ENC-test)
# holds ENC cells. They go into the PROFILE APK's assets only (git-ignored)
# and are never committed. Heavy: run one Android build at a time, and
# `./gradlew --stop` afterwards. Results land in build/start_perf/<model>/.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/app"
enc_dir="${ENC_DIR:-$HOME/Documents/Charts/ENC-test}"
assets="$app/android/app/src/profile/assets/flutter_assets/start-test"
out="$root/build/start_perf"
pkg=org.dhruvanav.dhruva
target="$app/integration_test/start_perf_test.dart"

build() {
  local kap_dir="${KAP_DIR:?set KAP_DIR to a folder of KAP files}"
  rm -rf "$assets"
  mkdir -p "$assets/kap" "$assets/enc"
  find "$kap_dir" -maxdepth 1 -iname '*.kap' -printf '%s %p\n' | sort -n | sed -n '1,300p' \
    | cut -d' ' -f2- | while IFS= read -r f; do cp "$f" "$assets/kap/"; done
  (cd "$enc_dir" && find . -type f -name '*.0[0-9][0-9]' -print) | while IFS= read -r rel; do
    mkdir -p "$assets/enc/$(dirname "$rel")"
    cp "$enc_dir/$rel" "$assets/enc/$rel"
  done
  (cd "$assets" && find kap enc -type f | sort) > "$assets/MANIFEST.txt"
  echo "Staged $(wc -l < "$assets/MANIFEST.txt") chart files"

  cd "$app"
  flutter build apk --profile --target-platform android-arm64 --target="$target"
  (cd android && ./gradlew --no-daemon app:assembleAndroidTest -Ptarget="$target")
  mkdir -p "$out"
  cp build/app/outputs/flutter-apk/app-profile.apk "$out/app-profile.apk"
  cp build/app/outputs/apk/androidTest/debug/app-debug-androidTest.apk "$out/app-androidTest.apk"
  rm -rf "$assets"
  echo "APKs in $out"
}

run() {
  local model="${1:-a04s}"
  local version
  version="$(gcloud firebase test android models describe "$model" \
    --format='value(supportedVersionIds[-1])' 2>/dev/null)"
  local dir="$out/$model"
  mkdir -p "$dir"
  local log="$dir/gcloud.log"
  gcloud firebase test android run \
    --type instrumentation \
    --app "$out/app-profile.apk" \
    --test "$out/app-androidTest.apk" \
    --device "model=$model,version=$version,locale=en,orientation=portrait" \
    --timeout 25m \
    --directories-to-pull "/sdcard/Android/data/$pkg/files" \
    --results-dir "dhruva-start-$(date +%Y%m%d-%H%M%S)" \
    2>&1 | tee "$log" || true
  local url gs json
  url="$(grep -o 'https://console.developers.google.com/storage/browser/[^] ]*' "$log" | head -1 || true)"
  [ -n "$url" ] || { echo "No results bucket in $log" >&2; return 1; }
  gs="gs://${url#https://console.developers.google.com/storage/browser/}"
  gcloud storage cp -r "${gs%/}/*" "$dir/" 2>&1 | tail -3
  json="$(find "$dir" -name dhruva_perf.json | head -1)"
  if [ -n "$json" ]; then echo "Results: $json"; cat "$json"
  else echo "No dhruva_perf.json; DHRUVA_PERF lines in logcat:"; grep -rh DHRUVA_PERF "$dir" | head -80 || true; fi
}

case "${1:-}" in
  build) build ;;
  run) run "${2:-}" ;;
  all) build; run "${2:-}" ;;
  *) sed -n 4,16p "$0"; exit 2 ;;
esac
