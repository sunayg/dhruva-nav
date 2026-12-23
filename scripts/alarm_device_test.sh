#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The anchor watch after the app is killed, on a real Android 14+ phone in
# Firebase Test Lab (issue #79): app/android/devicetest/.
#
#   scripts/alarm_device_test.sh build             # build both APKs
#   scripts/alarm_device_test.sh run [MODEL] [API] # default: akita (Pixel 8a), 35
#   scripts/alarm_device_test.sh all [MODEL] [API]
#
# APP_APK=path runs another app build, e.g. one broken on purpose to show
# the test fails when the watch is not restored; results then go to
# <model>-<api>-<apk name>/.
#
# Needs what scripts/tablet_perf.sh needs (flutter, cargo-ndk, the Android
# SDK, gcloud with Test Lab). The app is a debug build (the test ends its
# process with run-as) on the simulator (Test Lab phones have no GPS fix).
# Results land in build/alarm_device/<model>-<api>/; the steps are in
# alarm_device.txt and in logcat under DHRUVA_DEVICE.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/app"
out="$root/build/alarm_device"
testpkg=org.dhruvanav.dhruva.devicetest

build() {
  cd "$app"
  flutter build apk --debug --target-platform android-arm64 \
    --dart-define=DHRUVA_SIM=50.0,-4.0
  (cd android && ./gradlew :devicetest:assembleDebug -PdhruvaDeviceTest -Ptarget-platform=android-arm64)
  mkdir -p "$out"
  cp build/app/outputs/flutter-apk/app-debug.apk "$out/app-debug.apk"
  cp build/devicetest/outputs/apk/debug/devicetest-debug.apk "$out/devicetest.apk"
  echo "APKs in $out"
}

run() {
  local model="${1:-akita}" version="${2:-35}"
  local apk="${APP_APK:-$out/app-debug.apk}"
  local dir="$out/$model-$version"
  [ -z "${APP_APK:-}" ] || dir="$dir-$(basename "$apk" .apk)"
  mkdir -p "$dir"
  local log="$dir/gcloud.log"
  gcloud firebase test android run \
    --type instrumentation \
    --app "$apk" \
    --test "$out/devicetest.apk" \
    --device "model=$model,version=$version,locale=en,orientation=portrait" \
    --timeout 10m \
    --directories-to-pull "/sdcard/Android/data/$testpkg/files" \
    --results-dir "dhruva-alarm-$(date +%Y%m%d-%H%M%S)" \
    2>&1 | tee "$log" || true   # a failed test still has logs to fetch
  local url
  url="$(grep -o 'https://console.developers.google.com/storage/browser/[^] ]*' "$log" | head -1 || true)"
  [ -n "$url" ] || { echo "No results bucket in $log" >&2; return 1; }
  local gs="gs://${url#https://console.developers.google.com/storage/browser/}"
  gcloud storage cp -r "${gs%/}/*" "$dir/" 2>&1 | tail -3
  local txt
  txt="$(find "$dir" -name alarm_device.txt | head -1)"
  if [ -n "$txt" ]; then cat "$txt"
  else grep -rh DHRUVA_DEVICE "$dir" | head -120 || true; fi
}

case "${1:-}" in
  build) build ;;
  run) run "${2:-}" "${3:-}" ;;
  all) build; run "${2:-}" "${3:-}" ;;
  *) sed -n 4,16p "$0"; exit 2 ;;
esac
